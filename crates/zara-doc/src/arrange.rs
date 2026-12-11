//! Stacking order: bring objects to the front or back of what they are drawn among, or one
//! step forward or backward. An object is only ever moved among its own siblings (the other
//! children of its layer or group), so a shape inside a group stays in that group.

use std::collections::{HashMap, HashSet};

use kurbo::Rect;

use crate::{Command, DocError, Document, Editor, ObjId};

/// Where to move the selection in the paint order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arrange {
    /// On top of everything it is drawn among.
    ToFront,
    /// Underneath everything it is drawn among.
    ToBack,
    /// One step up: past the next sibling above that is not selected.
    Forward,
    /// One step down.
    Backward,
}

impl Arrange {
    /// The numbering the UI uses: 0 front, 1 forward, 2 backward, 3 back.
    pub fn from_index(i: i32) -> Option<Arrange> {
        Some(match i {
            0 => Arrange::ToFront,
            1 => Arrange::Forward,
            2 => Arrange::Backward,
            3 => Arrange::ToBack,
            _ => return None,
        })
    }
}

/// `siblings` (bottom first) reordered for `how`, given which of them are selected. Selected
/// objects keep their order relative to each other; a block of them moves as one.
fn reordered(siblings: &[ObjId], selected: &HashSet<ObjId>, how: Arrange) -> Vec<ObjId> {
    let sel = |id: &ObjId| selected.contains(id);
    let mut v = siblings.to_vec();
    match how {
        Arrange::ToFront => {
            v = siblings.iter().copied().filter(|i| !sel(i)).collect();
            v.extend(siblings.iter().copied().filter(sel));
        }
        Arrange::ToBack => {
            v = siblings.iter().copied().filter(sel).collect();
            v.extend(siblings.iter().copied().filter(|i| !sel(i)));
        }
        Arrange::Forward => {
            // From the top down, so each selected object passes one unselected neighbour and
            // a selected block moves together.
            for i in (0..v.len().saturating_sub(1)).rev() {
                if sel(&v[i]) && !sel(&v[i + 1]) {
                    v.swap(i, i + 1);
                }
            }
        }
        Arrange::Backward => {
            for i in 1..v.len() {
                if sel(&v[i]) && !sel(&v[i - 1]) {
                    v.swap(i, i - 1);
                }
            }
        }
    }
    v
}

impl Document {
    /// The moves that restack `ids` as `how` says, or `None` if nothing would change (already
    /// at the front, say). Layers are refused: they have their own ordering. Objects are
    /// grouped by parent and each group is restacked among its own siblings.
    pub fn arrange_command(
        &self,
        ids: &[ObjId],
        how: Arrange,
    ) -> Result<Option<Command>, DocError> {
        let mut by_parent: Vec<(ObjId, HashSet<ObjId>)> = Vec::new();
        let mut index: HashMap<ObjId, usize> = HashMap::new();
        for &id in ids {
            let n = self.node(id).ok_or(DocError::NoSuchNode(id))?;
            let parent = n.parent.ok_or(DocError::WrongKind(id))?;
            let at = *index.entry(parent).or_insert_with(|| {
                by_parent.push((parent, HashSet::new()));
                by_parent.len() - 1
            });
            by_parent[at].1.insert(id);
        }
        let mut cmds = Vec::new();
        for (parent, selected) in by_parent {
            let siblings = self
                .node(parent)
                .ok_or(DocError::NoSuchNode(parent))?
                .kind
                .children()
                .to_vec();
            let target = reordered(&siblings, &selected, how);
            // Fix positions bottom-up: whenever the object that belongs at position k is not
            // there, move it there (the index counts children after it is detached).
            let mut cur = siblings;
            for (k, &want) in target.iter().enumerate() {
                if cur[k] != want {
                    let from = cur.iter().position(|c| *c == want).expect("a sibling");
                    cur.remove(from);
                    cur.insert(k, want);
                    cmds.push(Command::Move {
                        id: want,
                        parent: Some(parent),
                        index: k,
                    });
                }
            }
        }
        Ok(match cmds.len() {
            0 => None,
            1 => cmds.pop(),
            _ => Some(Command::Batch(cmds)),
        })
    }
}

impl Editor {
    /// Restack the selection (one undo step). `NothingToDo` if it is already there.
    pub fn arrange(&mut self, ids: &[ObjId], how: Arrange) -> Result<Option<Rect>, DocError> {
        match self.doc.arrange_command(ids, how)? {
            Some(cmd) => self.exec(cmd),
            None => Err(DocError::NothingToDo),
        }
    }
}
