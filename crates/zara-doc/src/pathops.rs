//! Operations that rewrite paths: reverse direction, convert shapes to paths, join and
//! break. Also the helpers booleans share: finding the selected shapes and replacing them
//! with one path.

use std::collections::HashSet;

use kurbo::{Affine, BezPath, Ellipse, Rect, RoundedRect, Shape as _};

use crate::nodes::{NodePath, NodeRef, Subpath};
use crate::{Command, DocError, Document, Editor, Kind, Node, ObjId, SubTree};

/// The selected roots (selected nodes with no selected ancestor) and the visible leaf
/// shapes under them, both in paint order, bottom first. Layers are not allowed.
pub(crate) fn selected_shapes(
    doc: &Document,
    ids: &[ObjId],
) -> Result<(Vec<ObjId>, Vec<ObjId>), DocError> {
    let want: HashSet<ObjId> = ids.iter().copied().collect();
    for id in ids {
        let n = doc.node(*id).ok_or(DocError::NoSuchNode(*id))?;
        if n.parent.is_none() {
            return Err(DocError::WrongKind(*id)); // a layer is not an operand
        }
    }
    let (mut roots, mut leaves) = (Vec::new(), Vec::new());
    let mut stack: Vec<(ObjId, bool)> = doc.roots().iter().rev().map(|r| (*r, false)).collect();
    while let Some((id, inside)) = stack.pop() {
        let Some(n) = doc.node(id) else { continue };
        let selected = want.contains(&id);
        if selected && !inside {
            roots.push(id);
        }
        let inside = inside || selected;
        if n.kind.is_container() {
            stack.extend(n.kind.children().iter().rev().map(|c| (*c, inside)));
        } else if inside && doc.is_visible(id) {
            leaves.push(id);
        }
    }
    Ok((roots, leaves))
}

/// Tolerance used when turning rectangles and ellipses into paths: far below anything
/// visible, so the conversion is not a visible change.
const CONVERT_TOLERANCE: f64 = 1e-3;

/// Two anchors this close are the same point.
const SAME_POINT: f64 = 1e-6;

impl Editor {
    /// Replace the `roots` (and so everything under them) with one new path given in
    /// world space. It takes the style of the bottom-most of `leaves` (borrowing a fill
    /// from another if that has none) and sits where the bottom-most root was. One undo step.
    pub(crate) fn replace_with_path(
        &mut self,
        roots: &[ObjId],
        leaves: &[ObjId],
        world: BezPath,
    ) -> Result<(ObjId, Option<Rect>), DocError> {
        let lowest = *roots.first().ok_or(DocError::NothingToDo)?;
        let parent = self
            .doc
            .node(lowest)
            .and_then(|n| n.parent)
            .ok_or(DocError::BadIndex)?;
        let index = self
            .doc
            .node(parent)
            .and_then(|p| p.kind.children().iter().position(|c| *c == lowest))
            .ok_or(DocError::BadIndex)?;
        let inv = self
            .doc
            .world_transform(parent)
            .map(|t| t.inverse())
            .filter(|t| t.determinant().is_finite())
            .unwrap_or(Affine::IDENTITY);

        let mut style = leaves
            .first()
            .and_then(|l| self.doc.node(*l))
            .map(|n| n.style.clone())
            .unwrap_or_default();
        if style.fill.is_none() {
            style.fill = leaves
                .iter()
                .filter_map(|l| self.doc.node(*l))
                .find_map(|n| n.style.fill.clone());
        }
        let id = self.doc.alloc_id();
        let node = Node::new(id, Kind::Path(inv * world)).with_style(style);

        let mut cmds: Vec<Command> = roots.iter().map(|r| Command::Remove { id: *r }).collect();
        cmds.push(Command::Add {
            parent: Some(parent),
            index,
            subtree: SubTree::single(node),
        });
        let dirty = self.exec(Command::Batch(cmds))?;
        Ok((id, dirty))
    }

    /// Reverse the direction of every path among the selected shapes (anything else is
    /// left alone). Closed paths keep their first anchor. One undo step. Fails with
    /// `NothingToDo` if no path is selected.
    pub fn reverse_paths(&mut self, ids: &[ObjId]) -> Result<Option<Rect>, DocError> {
        let (_, leaves) = selected_shapes(&self.doc, ids)?;
        let cmds: Vec<Command> = leaves
            .iter()
            .filter_map(|id| match &self.doc.node(*id)?.kind {
                Kind::Path(p) => {
                    let mut np = NodePath::from_bezpath(p);
                    for sp in &mut np.subpaths {
                        *sp = sp.reversed();
                    }
                    Some(Command::SetKind {
                        id: *id,
                        kind: Kind::Path(np.to_bezpath()),
                    })
                }
                _ => None,
            })
            .collect();
        if cmds.is_empty() {
            return Err(DocError::NothingToDo);
        }
        self.exec(Command::Batch(cmds))
    }

    /// Turn every rectangle and ellipse among the selected shapes into an ordinary path
    /// (same look, same place, editable with the node tool). Paths are left alone. One
    /// undo step. Fails with `NothingToDo` if there was nothing to convert.
    pub fn objects_to_paths(&mut self, ids: &[ObjId]) -> Result<Option<Rect>, DocError> {
        let (_, leaves) = selected_shapes(&self.doc, ids)?;
        let cmds: Vec<Command> = leaves
            .iter()
            .filter_map(|id| {
                let path = match &self.doc.node(*id)?.kind {
                    Kind::Rect { w, h, radius } if *radius > 0.0 => {
                        RoundedRect::new(0.0, 0.0, *w, *h, *radius).to_path(CONVERT_TOLERANCE)
                    }
                    Kind::Rect { w, h, .. } => {
                        Rect::new(0.0, 0.0, *w, *h).to_path(CONVERT_TOLERANCE)
                    }
                    Kind::Ellipse { rx, ry } => {
                        Ellipse::new((0.0, 0.0), (*rx, *ry), 0.0).to_path(CONVERT_TOLERANCE)
                    }
                    // Text becomes the outlines of its letters (the layout is final here, so
                    // what you see is what you get; the text itself is no longer editable).
                    k @ Kind::Text { .. } => k.local_path()?,
                    _ => return None,
                };
                Some(Command::SetKind {
                    id: *id,
                    kind: Kind::Path(path),
                })
            })
            .collect();
        if cmds.is_empty() {
            return Err(DocError::NothingToDo);
        }
        self.exec(Command::Batch(cmds))
    }

    /// Join open paths end to end into one, as one undo step.
    ///
    /// With one path selected it is closed: the ends are merged if they coincide,
    /// otherwise a straight segment is added. With several, the first (bottom-most) is
    /// extended repeatedly with whichever remaining path has an end nearest one of its
    /// ends, reversing that path if needed; ends that coincide merge into one anchor and
    /// others are bridged with a straight segment. The result takes the bottom path's
    /// style and place.
    ///
    /// Every selected shape must be a path with a single open subpath (`WrongKind`
    /// otherwise); closing needs at least three anchors.
    pub fn join_paths(&mut self, ids: &[ObjId]) -> Result<(ObjId, Option<Rect>), DocError> {
        let (roots, leaves) = selected_shapes(&self.doc, ids)?;
        if leaves.is_empty() {
            return Err(DocError::NothingToDo);
        }
        let mut parts: Vec<Subpath> = Vec::new();
        for id in &leaves {
            let n = self.doc.node(*id).ok_or(DocError::NoSuchNode(*id))?;
            let Kind::Path(local) = &n.kind else {
                return Err(DocError::WrongKind(*id));
            };
            let world = self
                .doc
                .world_transform(*id)
                .ok_or(DocError::NoSuchNode(*id))?;
            let np = NodePath::from_bezpath(local).transformed(world);
            match np.subpaths.as_slice() {
                [sp] if !sp.closed && sp.anchors.len() >= 2 => parts.push(sp.clone()),
                _ => return Err(DocError::WrongKind(*id)),
            }
        }
        let joined = if parts.len() == 1 {
            let mut sp = parts.pop().expect("one part");
            if !close_subpath(&mut sp) {
                return Err(DocError::WrongKind(leaves[0]));
            }
            sp
        } else {
            join_chain(parts)
        };
        let world = NodePath {
            subpaths: vec![joined],
        }
        .to_bezpath();
        self.replace_with_path(&roots, &leaves, world)
    }

    /// Cut the path `id` at anchor `node`.
    ///
    /// An interior anchor of an open path splits it in two: the original object keeps the
    /// first part and a new object just above it (same style and transform) takes the
    /// second. On a closed path the cut opens it, so it starts and ends at that anchor.
    /// An end anchor of an open path cannot be cut (`NothingToDo`). One undo step.
    /// Returns the new object, if any, and the dirty rectangle.
    pub fn break_path(
        &mut self,
        id: ObjId,
        node: NodeRef,
    ) -> Result<(Option<ObjId>, Option<Rect>), DocError> {
        let n = self.doc.node(id).ok_or(DocError::NoSuchNode(id))?;
        let Kind::Path(local) = &n.kind else {
            return Err(DocError::WrongKind(id));
        };
        let np = NodePath::from_bezpath(local);
        let (first, second) = np.break_at(node).ok_or(DocError::NothingToDo)?;
        let (parent, transform, style) = (n.parent, n.transform, n.style.clone());
        let mut cmds = vec![Command::SetKind {
            id,
            kind: Kind::Path(first.to_bezpath()),
        }];
        let mut new_id = None;
        if let Some(sp) = second {
            let parent = parent.ok_or(DocError::BadIndex)?;
            let index = self
                .doc
                .node(parent)
                .and_then(|p| p.kind.children().iter().position(|c| *c == id))
                .ok_or(DocError::BadIndex)?;
            let nid = self.doc.alloc_id();
            let piece = Node::new(
                nid,
                Kind::Path(NodePath { subpaths: vec![sp] }.to_bezpath()),
            )
            .with_transform(transform)
            .with_style(style);
            cmds.push(Command::Add {
                parent: Some(parent),
                index: index + 1,
                subtree: SubTree::single(piece),
            });
            new_id = Some(nid);
        }
        let dirty = self.exec(Command::Batch(cmds))?;
        Ok((new_id, dirty))
    }
}

/// Close an open subpath in place. Ends that coincide merge into one anchor (keeping the
/// arriving handle of the last and the leaving handle of the first); otherwise the
/// closing segment is straight. False if there are fewer than three anchors to close.
fn close_subpath(sp: &mut Subpath) -> bool {
    let n = sp.anchors.len();
    if n < 3 {
        return false;
    }
    let (first, last) = (sp.anchors[0], sp.anchors[n - 1]);
    if (first.pos - last.pos).hypot() <= SAME_POINT {
        sp.anchors[0].handle_in = last.handle_in;
        sp.anchors.pop();
        if sp.anchors.len() < 3 {
            return false;
        }
    } else {
        sp.anchors[n - 1].handle_out = kurbo::Vec2::ZERO;
        sp.anchors[0].handle_in = kurbo::Vec2::ZERO;
    }
    sp.closed = true;
    true
}

/// Join `b`'s start onto `a`'s end: a shared point merges, a gap gets a straight segment.
fn join_ends(mut a: Subpath, b: Subpath) -> Subpath {
    let (tail, head) = (*a.anchors.last().expect("non-empty"), b.anchors[0]);
    if (tail.pos - head.pos).hypot() <= SAME_POINT {
        let merged = crate::pen::Anchor {
            pos: tail.pos,
            handle_in: tail.handle_in,
            handle_out: head.handle_out,
        };
        *a.anchors.last_mut().expect("non-empty") = merged;
        a.anchors.extend(b.anchors.into_iter().skip(1));
    } else {
        a.anchors.last_mut().expect("non-empty").handle_out = kurbo::Vec2::ZERO;
        let mut rest = b.anchors;
        rest[0].handle_in = kurbo::Vec2::ZERO;
        a.anchors.extend(rest);
    }
    a
}

/// Chain several open subpaths into one, always attaching the remaining path whose end is
/// nearest one of the chain's ends.
fn join_chain(mut parts: Vec<Subpath>) -> Subpath {
    let mut chain = parts.remove(0);
    while !parts.is_empty() {
        let (head, tail) = (
            chain.anchors[0].pos,
            chain.anchors.last().expect("non-empty").pos,
        );
        // (distance, index, attach at the chain's tail?, reverse the new part?)
        let mut best: Option<(f64, usize, bool, bool)> = None;
        for (i, p) in parts.iter().enumerate() {
            let (ps, pe) = (p.anchors[0].pos, p.anchors.last().expect("non-empty").pos);
            for (d, at_tail, reverse) in [
                ((tail - ps).hypot(), true, false),
                ((tail - pe).hypot(), true, true),
                ((head - pe).hypot(), false, false),
                ((head - ps).hypot(), false, true),
            ] {
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, at_tail, reverse));
                }
            }
        }
        let (_, i, at_tail, reverse) = best.expect("parts is not empty");
        let mut part = parts.remove(i);
        if reverse {
            part = part.reversed();
        }
        chain = if at_tail {
            join_ends(chain, part)
        } else {
            join_ends(part, chain)
        };
    }
    chain
}
