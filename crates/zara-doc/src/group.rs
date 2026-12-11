//! Grouping: wrap objects in a group, or dissolve groups back into their members.
//!
//! Both keep every shape exactly where it is on screen: reparenting an object compensates its
//! transform for the difference between the old and new parents. A set of objects has at most
//! one group: grouping what already is exactly one group's contents does nothing, so groups
//! are never wrapped around the same set twice.

use std::collections::HashSet;

use kurbo::{Affine, Rect};

use crate::pathops::selected_shapes;
use crate::{Command, DocError, Document, Editor, Kind, Node, ObjId, SubTree};

impl Document {
    /// The commands that wrap the selected objects in a new group `group_id`.
    ///
    /// The group goes where the topmost selected object is (in its parent, directly above it),
    /// and the members keep their paint order relative to each other. Members may come from
    /// different parents; each one's transform is adjusted so it does not move.
    ///
    /// `NothingToDo` for fewer than two objects (nested selections count as their outermost
    /// object), and when the objects already are exactly the contents of one group.
    pub fn group_command(&self, ids: &[ObjId], group_id: ObjId) -> Result<Command, DocError> {
        let (roots, _) = selected_shapes(self, ids)?;
        if roots.len() < 2 {
            return Err(DocError::NothingToDo);
        }
        let parent_of = |id: ObjId| self.node(id).and_then(|n| n.parent);
        // Exactly one group's contents already: grouping again would only nest an identical group.
        let first_parent = parent_of(roots[0]);
        if roots.iter().all(|r| parent_of(*r) == first_parent) {
            if let Some(p) = first_parent.and_then(|p| self.node(p)) {
                if matches!(p.kind, Kind::Group { .. })
                    && p.kind.children().iter().copied().collect::<HashSet<_>>()
                        == roots.iter().copied().collect::<HashSet<_>>()
                {
                    return Err(DocError::NothingToDo);
                }
            }
        }
        let top = *roots.last().expect("two or more roots");
        let target = parent_of(top).ok_or(DocError::WrongKind(top))?;
        let top_index = self
            .node(target)
            .and_then(|t| t.kind.children().iter().position(|c| *c == top))
            .ok_or(DocError::BadIndex)?;
        let target_world = self.world_transform(target).unwrap_or(Affine::IDENTITY);
        let mut cmds = vec![Command::Add {
            parent: Some(target),
            index: top_index + 1,
            subtree: SubTree::single(Node::new(group_id, Kind::Group { children: vec![] })),
        }];
        for (k, r) in roots.iter().enumerate() {
            let n = self.node(*r).ok_or(DocError::NoSuchNode(*r))?;
            cmds.push(Command::Move {
                id: *r,
                parent: Some(group_id),
                index: k,
            });
            if n.parent != Some(target) {
                let old_world = n
                    .parent
                    .and_then(|p| self.world_transform(p))
                    .unwrap_or(Affine::IDENTITY);
                cmds.push(Command::SetTransform {
                    id: *r,
                    transform: target_world.inverse() * old_world * n.transform,
                });
            }
        }
        Ok(Command::Batch(cmds))
    }

    /// The commands that dissolve the selected groups: the members take the group's place in its
    /// parent, in the same order, with the group's transform folded into theirs. Also returns
    /// what to select afterwards: the freed members, plus any selected object that is not a group.
    ///
    /// A group with a clipping outline is left alone (dissolving it would change what is visible).
    /// `NothingToDo` if no selected group can be dissolved.
    pub fn ungroup_command(&self, ids: &[ObjId]) -> Result<(Command, Vec<ObjId>), DocError> {
        let (roots, _) = selected_shapes(self, ids)?;
        let dissolvable = |id: &ObjId| {
            self.node(*id)
                .is_some_and(|n| matches!(n.kind, Kind::Group { .. }) && n.clip.is_none())
        };
        let mut cmds = Vec::new();
        // Topmost first: freeing a group only shifts positions above it, so the positions of
        // the groups still to do, which are lower in the same parent, stay valid.
        for g in roots.iter().rev().filter(|r| dissolvable(r)) {
            let node = self.node(*g).ok_or(DocError::NoSuchNode(*g))?;
            let parent = node.parent.ok_or(DocError::WrongKind(*g))?;
            let at = self
                .node(parent)
                .and_then(|p| p.kind.children().iter().position(|c| c == g))
                .ok_or(DocError::BadIndex)?;
            for (k, c) in node.kind.children().iter().enumerate() {
                let child = self.node(*c).ok_or(DocError::NoSuchNode(*c))?;
                cmds.push(Command::Move {
                    id: *c,
                    parent: Some(parent),
                    index: at + k,
                });
                cmds.push(Command::SetTransform {
                    id: *c,
                    transform: node.transform * child.transform,
                });
            }
            cmds.push(Command::Remove { id: *g });
        }
        if cmds.is_empty() {
            return Err(DocError::NothingToDo);
        }
        let mut selection = Vec::new();
        for r in &roots {
            if dissolvable(r) {
                selection.extend(
                    self.node(*r)
                        .map(|n| n.kind.children().to_vec())
                        .unwrap_or_default(),
                );
            } else {
                selection.push(*r);
            }
        }
        Ok((Command::Batch(cmds), selection))
    }
}

impl Editor {
    /// Group the selected objects (one undo step). Returns the new group.
    pub fn group(&mut self, ids: &[ObjId]) -> Result<(ObjId, Option<Rect>), DocError> {
        let id = self.doc.alloc_id();
        let cmd = self.doc.group_command(ids, id)?;
        let dirty = self.exec(cmd)?;
        Ok((id, dirty))
    }

    /// Dissolve the selected groups (one undo step). Returns what to select afterwards.
    pub fn ungroup(&mut self, ids: &[ObjId]) -> Result<(Vec<ObjId>, Option<Rect>), DocError> {
        let (cmd, selection) = self.doc.ungroup_command(ids)?;
        let dirty = self.exec(cmd)?;
        Ok((selection, dirty))
    }
}
