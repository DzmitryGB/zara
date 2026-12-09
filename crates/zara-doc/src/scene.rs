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
        Paint::Linear { p0, p1, stops: s } => RPaint::Linear {
            p0: *p0,
            p1: *p1,
            stops: stops(s),
        },
        Paint::Radial {
            center,
            radius,
            stops: s,
        } => RPaint::Radial {
            center: *center,
            radius: *radius,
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

/// Flatten the visible document into a renderer scene, in paint order.
///
/// Shapes keep their local-space geometry and carry their world transform, so
/// gradients and stroke widths scale with the object.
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
            kind => {
                if n.style.fill.is_none() && n.style.stroke.is_none() {
                    continue;
                }
                let (Some(world), Some(path), Some(bounds)) = (
                    doc.world_transform(id),
                    kind.local_path(),
                    doc.bounds_of(id),
                ) else {
                    continue;
                };
                objects.push(PathObj::styled(
                    id.0,
                    bounds,
                    Arc::new(path),
                    world,
                    n.style.fill.as_ref().map(paint),
                    n.style.stroke.as_ref().map(stroke),
                ));
            }
        }
    }
    Scene { objects }
}
