//! Selection: which objects are selected, how clicks and rubber bands change it,
//! and the undoable edits (move, delete) applied to it.
//!
//! The selection holds *selectable* nodes: the outermost non-layer ancestor of
//! whatever was clicked, so clicking a shape inside a group selects the group.

use std::collections::HashSet;

use kurbo::{Affine, Point, Rect};

use crate::{Command, Document, ObjId, Style};

/// How a rubber band decides what it selects.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RectMode {
    /// Only objects fully inside the rectangle.
    Contain,
    /// Anything the rectangle touches.
    Touch,
}

/// What a mouse press means for the tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressAction {
    /// The press landed on a selected object: dragging moves the selection.
    Move,
    /// Shift-click removed an object from the selection.
    Deselected,
    /// The press landed on empty space: dragging draws a rubber band.
    Marquee,
}

#[derive(Clone, Debug, Default)]
pub struct Selection {
    ids: Vec<ObjId>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ids(&self) -> &[ObjId] {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: ObjId) -> bool {
        self.ids.contains(&id)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// Replace the selection with exactly `ids`.
    pub fn set(&mut self, ids: &[ObjId]) {
        self.ids.clear();
        self.ids.extend_from_slice(ids);
    }

    fn add(&mut self, id: ObjId) {
        if !self.contains(id) {
            self.ids.push(id);
        }
    }

    /// Union of the selected objects' bounds in world space.
    pub fn bounds(&self, doc: &Document) -> Option<Rect> {
        self.ids
            .iter()
            .filter_map(|id| doc.subtree_bounds(*id))
            .reduce(|a, b| a.union(b))
    }

    /// Every shape under the selection (what the renderer must draw as the moving layer).
    pub fn shape_ids(&self, doc: &Document) -> HashSet<ObjId> {
        self.ids
            .iter()
            .flat_map(|id| doc.subtree_ids(*id))
            .collect()
    }

    /// Drop ids that no longer exist (after undo, delete, ...).
    pub fn retain_existing(&mut self, doc: &Document) {
        self.ids.retain(|id| doc.node(*id).is_some());
    }

    /// Handle a mouse press at world point `p`. `tol` is the pick tolerance in
    /// world units; `additive` is the shift key.
    pub fn press(&mut self, doc: &Document, p: Point, tol: f64, additive: bool) -> PressAction {
        match doc.hit_test(p, tol).map(|h| doc.selectable_ancestor(h)) {
            Some(id) if self.contains(id) => {
                if additive {
                    self.ids.retain(|s| *s != id);
                    PressAction::Deselected
                } else {
                    PressAction::Move
                }
            }
            Some(id) => {
                if !additive {
                    self.ids.clear();
                }
                self.add(id);
                PressAction::Move
            }
            None => {
                if !additive {
                    self.ids.clear();
                }
                PressAction::Marquee
            }
        }
    }

    /// Rubber band. `RectMode::Contain` selects objects lying entirely inside `r`;
    /// `RectMode::Touch` selects anything whose outline or fill overlaps it.
    pub fn select_rect(&mut self, doc: &Document, r: Rect, mode: RectMode, additive: bool) {
        if !additive {
            self.ids.clear();
        }
        let mut done = HashSet::new();
        let mut found: Vec<ObjId> = Vec::new();
        for shape in doc.query_rect(r) {
            if !doc.is_visible(shape) {
                continue;
            }
            let anc = doc.selectable_ancestor(shape);
            if done.contains(&anc) {
                continue;
            }
            let hit = match mode {
                RectMode::Contain => doc
                    .subtree_bounds(anc)
                    .is_some_and(|b| b.x0 >= r.x0 && b.y0 >= r.y0 && b.x1 <= r.x1 && b.y1 <= r.y1),
                // Any visible part of the group touching is enough.
                RectMode::Touch => doc
                    .subtree_ids(anc)
                    .into_iter()
                    .any(|i| doc.is_visible(i) && doc.touches_rect(i, r)),
            };
            if mode == RectMode::Contain || hit {
                done.insert(anc);
            }
            if hit {
                found.push(anc);
            }
        }
        found.sort();
        for id in found {
            self.add(id);
        }
    }

    /// Select every visible top-level object on every layer.
    pub fn select_all(&mut self, doc: &Document) {
        self.ids.clear();
        for layer in doc.roots() {
            if let Some(n) = doc.node(*layer) {
                for c in n.kind.children() {
                    if doc.is_visible(*c) {
                        self.ids.push(*c);
                    }
                }
            }
        }
    }
}

impl Document {
    /// One undoable step that translates `ids` by (`dx`, `dy`) in world space.
    ///
    /// Each object's transform is relative to its parent, so the world-space
    /// delta is converted through the parent's transform.
    pub fn move_command(&self, ids: &[ObjId], dx: f64, dy: f64) -> Command {
        self.transform_command(ids, Affine::translate((dx, dy)))
    }

    /// One undoable step that applies the world-space affine `xf` to each of `ids`
    /// (scale, rotate, skew, move...). Because each transform is relative to its
    /// parent, `xf` is conjugated by the parent's world transform, so a selection
    /// inside a rotated or scaled group still transforms as the user sees it.
    pub fn transform_command(&self, ids: &[ObjId], xf: Affine) -> Command {
        let cmds = ids
            .iter()
            .filter_map(|id| {
                let n = self.node(*id)?;
                let parent_world = n
                    .parent
                    .and_then(|p| self.world_transform(p))
                    .unwrap_or(Affine::IDENTITY);
                let transform = parent_world.inverse() * xf * parent_world * n.transform;
                Some(Command::SetTransform { id: *id, transform })
            })
            .collect();
        Command::Batch(cmds)
    }

    /// A command that changes the style of every painted shape in `ids` (and inside any
    /// groups among them) by applying `f` to a copy of its current style.
    pub fn restyle_command(&self, ids: &[ObjId], f: impl Fn(&mut Style)) -> Command {
        let mut cmds = Vec::new();
        for id in ids {
            for shape in self.subtree_ids(*id) {
                let Some(n) = self.node(shape) else { continue };
                if n.kind.is_container() {
                    continue;
                }
                let mut style = n.style.clone();
                f(&mut style);
                if style != n.style {
                    cmds.push(Command::SetStyle {
                        id: shape,
                        style: Box::new(style),
                    });
                }
            }
        }
        Command::Batch(cmds)
    }

    /// The style of the first painted shape in `ids` (looking inside groups), which is
    /// what a properties panel shows for a selection.
    pub fn first_style(&self, ids: &[ObjId]) -> Option<Style> {
        ids.iter()
            .flat_map(|id| self.subtree_ids(*id))
            .filter_map(|id| self.node(id))
            .find(|n| !n.kind.is_container())
            .map(|n| n.style.clone())
    }

    /// One undoable step that removes `ids` (and everything under them).
    pub fn delete_command(&self, ids: &[ObjId]) -> Command {
        Command::Batch(
            ids.iter()
                .filter(|id| self.node(**id).is_some())
                .map(|id| Command::Remove { id: *id })
                .collect(),
        )
    }
}
