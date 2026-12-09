use kurbo::BezPath;
use zara_render::{PathObj, Scene};

use crate::{Document, Kind, ObjId, Paint};

fn first_color(p: &Paint) -> [u8; 4] {
    match p {
        Paint::Solid(c) => *c,
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
            stops.first().map_or([0, 0, 0, 255], |s| s.color)
        }
    }
}

/// Flatten the visible document into a renderer scene, in paint order.
///
/// The renderer currently draws solid fills only: gradients fall back to their
/// first stop and strokes are not drawn yet.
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
                let (Some(fill), Some(world), Some(path)) =
                    (&n.style.fill, doc.world_transform(id), kind.local_path())
                else {
                    continue;
                };
                let world_path: BezPath = world * path;
                objects.push(PathObj::from_path(id.0, world_path, first_color(fill)));
            }
        }
    }
    Scene { objects }
}
