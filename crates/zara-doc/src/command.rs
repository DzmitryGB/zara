use kurbo::Rect;

use crate::{DocError, Document, Kind, Node, ObjId, Style};

/// A node and all its descendants, root first, in pre-order.
#[derive(Clone, Debug, PartialEq)]
pub struct SubTree {
    pub nodes: Vec<Node>,
}

impl SubTree {
    pub fn single(node: Node) -> Self {
        Self { nodes: vec![node] }
    }

    pub fn root(&self) -> ObjId {
        self.nodes[0].id
    }
}

/// An edit. Applying one yields its exact inverse, which is what undo stores.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Insert a subtree under `parent` (`None` for a layer) at child `index`.
    Add {
        parent: Option<ObjId>,
        index: usize,
        subtree: SubTree,
    },
    Remove {
        id: ObjId,
    },
    SetTransform {
        id: ObjId,
        transform: kurbo::Affine,
    },
    SetStyle {
        id: ObjId,
        style: Box<Style>,
    },
    /// Replace a shape's geometry (path, rect or ellipse).
    SetKind {
        id: ObjId,
        kind: Kind,
    },
    SetVisible {
        id: ObjId,
        visible: bool,
    },
    /// Limit a layer or group to an outline (`None` removes the limit).
    SetClip {
        id: ObjId,
        clip: Option<kurbo::BezPath>,
    },
    /// Rename an object (`None` clears the name).
    SetName {
        id: ObjId,
        name: Option<String>,
    },
    /// Reparent and/or reorder. `index` counts children after the node is detached.
    Move {
        id: ObjId,
        parent: Option<ObjId>,
        index: usize,
    },
    /// Several edits as one undo step; all-or-nothing.
    Batch(Vec<Command>),
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

impl Document {
    pub(crate) fn preorder(&self, id: ObjId) -> Vec<Node> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            if let Some(n) = self.nodes.get(&cur) {
                out.push(n.clone());
                stack.extend(n.kind.children().iter().rev().copied());
            }
        }
        out
    }

    fn children_of(&mut self, parent: Option<ObjId>) -> Result<&mut Vec<ObjId>, DocError> {
        match parent {
            None => Ok(&mut self.roots),
            Some(p) => self
                .nodes
                .get_mut(&p)
                .ok_or(DocError::NoSuchNode(p))?
                .kind
                .children_mut()
                .ok_or(DocError::NotAContainer(p)),
        }
    }

    fn check_parent(&self, id: ObjId, kind: &Kind, parent: Option<ObjId>) -> Result<(), DocError> {
        match (kind, parent) {
            (Kind::Layer { .. }, None) => Ok(()),
            (Kind::Layer { .. }, Some(_)) | (_, None) => Err(DocError::BadParent(id)),
            (_, Some(p)) => match self.nodes.get(&p) {
                None => Err(DocError::NoSuchNode(p)),
                Some(pn) if pn.kind.is_container() => Ok(()),
                Some(_) => Err(DocError::NotAContainer(p)),
            },
        }
    }

    fn is_in_subtree(&self, candidate: ObjId, root: ObjId) -> bool {
        let mut cur = Some(candidate);
        while let Some(c) = cur {
            if c == root {
                return true;
            }
            cur = self.nodes.get(&c).and_then(|n| n.parent);
        }
        false
    }

    /// Apply `cmd`; returns the inverse command and the world-space dirty rectangle.
    pub fn apply(&mut self, cmd: Command) -> Result<(Command, Option<Rect>), DocError> {
        if matches!(
            cmd,
            Command::Add { .. }
                | Command::Remove { .. }
                | Command::Move { .. }
                | Command::SetVisible { .. }
                | Command::SetClip { .. }
        ) {
            self.structure_epoch += 1;
        }
        match cmd {
            Command::Add {
                parent,
                index,
                subtree,
            } => {
                let root = subtree.root();
                self.check_parent(root, &subtree.nodes[0].kind, parent)?;
                if let Some(n) = subtree
                    .nodes
                    .iter()
                    .find(|n| self.nodes.contains_key(&n.id))
                {
                    return Err(DocError::DuplicateId(n.id));
                }
                if index > self.children_of(parent)?.len() {
                    return Err(DocError::BadIndex);
                }
                for n in &subtree.nodes {
                    self.next_id = self.next_id.max(n.id.0 + 1);
                }
                for (i, mut n) in subtree.nodes.into_iter().enumerate() {
                    if i == 0 {
                        n.parent = parent;
                    }
                    self.nodes.insert(n.id, n);
                }
                self.children_of(parent)?.insert(index, root);
                let dirty = self.refresh_bounds(root);
                Ok((Command::Remove { id: root }, dirty))
            }
            Command::Remove { id } => {
                let node = self.nodes.get(&id).ok_or(DocError::NoSuchNode(id))?;
                let parent = node.parent;
                let subtree = SubTree {
                    nodes: self.preorder(id),
                };
                let siblings = self.children_of(parent)?;
                let index = siblings
                    .iter()
                    .position(|s| *s == id)
                    .ok_or(DocError::BadIndex)?;
                siblings.remove(index);
                let mut dirty = None;
                for n in &subtree.nodes {
                    dirty = union(dirty, self.unindex(n.id));
                    self.nodes.remove(&n.id);
                }
                Ok((
                    Command::Add {
                        parent,
                        index,
                        subtree,
                    },
                    dirty,
                ))
            }
            Command::SetTransform { id, transform } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                let old = std::mem::replace(&mut n.transform, transform);
                let dirty = self.refresh_bounds(id);
                Ok((Command::SetTransform { id, transform: old }, dirty))
            }
            Command::SetStyle { id, style } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                let old = Box::new(std::mem::replace(&mut n.style, *style));
                let dirty = self.refresh_bounds(id);
                Ok((Command::SetStyle { id, style: old }, dirty))
            }
            Command::SetKind { id, kind } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                if n.kind.is_container() || kind.is_container() {
                    return Err(DocError::WrongKind(id));
                }
                let old = std::mem::replace(&mut n.kind, kind);
                let dirty = self.refresh_bounds(id);
                Ok((Command::SetKind { id, kind: old }, dirty))
            }
            Command::SetVisible { id, visible } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                let old = std::mem::replace(&mut n.visible, visible);
                // Bounds don't change, but everything under the node repaints.
                let mut dirty = None;
                let mut stack = vec![id];
                while let Some(c) = stack.pop() {
                    if let Some(n) = self.nodes.get(&c) {
                        stack.extend(n.kind.children().iter().copied());
                    }
                    dirty = union(dirty, self.bounds.get(&c).copied());
                }
                Ok((Command::SetVisible { id, visible: old }, dirty))
            }
            Command::SetClip { id, clip } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                if !n.kind.is_container() {
                    return Err(DocError::NotAContainer(id));
                }
                let old = std::mem::replace(&mut n.clip, clip);
                // Everything inside may now show more or less; refresh_bounds covers the
                // whole subtree and reports old and new areas.
                let dirty = self.refresh_bounds(id);
                Ok((Command::SetClip { id, clip: old }, dirty))
            }
            Command::SetName { id, name } => {
                let n = self.nodes.get_mut(&id).ok_or(DocError::NoSuchNode(id))?;
                let old = std::mem::replace(&mut n.name, name);
                Ok((Command::SetName { id, name: old }, None))
            }
            Command::Move { id, parent, index } => {
                let node = self.nodes.get(&id).ok_or(DocError::NoSuchNode(id))?;
                self.check_parent(id, &node.kind.clone(), parent)?;
                if let Some(p) = parent {
                    if self.is_in_subtree(p, id) {
                        return Err(DocError::Cycle(id));
                    }
                }
                let old_parent = self.nodes[&id].parent;
                let old_siblings = self.children_of(old_parent)?;
                let old_index = old_siblings
                    .iter()
                    .position(|s| *s == id)
                    .ok_or(DocError::BadIndex)?;
                old_siblings.remove(old_index);
                let new_siblings = self.children_of(parent)?;
                if index > new_siblings.len() {
                    // Undo the detach before failing so the document is untouched.
                    self.children_of(old_parent)?.insert(old_index, id);
                    return Err(DocError::BadIndex);
                }
                new_siblings.insert(index, id);
                self.nodes.get_mut(&id).unwrap().parent = parent;
                let dirty = self.refresh_bounds(id);
                Ok((
                    Command::Move {
                        id,
                        parent: old_parent,
                        index: old_index,
                    },
                    dirty,
                ))
            }
            Command::Batch(cmds) => {
                let mut inverses = Vec::with_capacity(cmds.len());
                let mut dirty = None;
                for c in cmds {
                    match self.apply(c) {
                        Ok((inv, d)) => {
                            inverses.push(inv);
                            dirty = union(dirty, d);
                        }
                        Err(e) => {
                            // Roll back what was applied, newest first.
                            for inv in inverses.into_iter().rev() {
                                self.apply(inv).expect("rollback of an applied command");
                            }
                            return Err(e);
                        }
                    }
                }
                inverses.reverse();
                Ok((Command::Batch(inverses), dirty))
            }
        }
    }
}

/// A document plus its undo/redo history.
pub struct Editor {
    pub doc: Document,
    /// Each entry carries the serial of the edit it belongs to, which follows it through
    /// undo and redo (see `state_id`).
    undo: Vec<(Command, u64)>,
    redo: Vec<(Command, u64)>,
    /// Merge key of the top undo entry, if it may absorb further edits (see `exec_merging`).
    merge_key: Option<u64>,
    /// Serial given to the next edit; never reused.
    next_serial: u64,
}

impl Editor {
    /// A new document with one empty layer (not part of the history).
    pub fn new() -> Self {
        let mut doc = Document::new();
        let id = doc.alloc_id();
        let mut layer = Node::new(id, Kind::Layer { children: vec![] });
        // Named explicitly: default names are positional, so an unnamed layer would be
        // relabelled whenever layers are reordered.
        layer.name = Some("Layer 1".to_string());
        doc.apply(Command::Add {
            parent: None,
            index: 0,
            subtree: SubTree::single(layer),
        })
        .expect("add first layer");
        Self {
            doc,
            undo: vec![],
            redo: vec![],
            next_serial: 1,
            merge_key: None,
        }
    }

    pub fn from_document(doc: Document) -> Self {
        Self {
            doc,
            undo: vec![],
            redo: vec![],
            next_serial: 1,
            merge_key: None,
        }
    }

    /// Run a command as one undo step. Returns the dirty rectangle.
    pub fn exec(&mut self, cmd: Command) -> Result<Option<Rect>, DocError> {
        let (inverse, dirty) = self.doc.apply(cmd)?;
        self.undo.push((inverse, self.next_serial));
        self.next_serial += 1;
        self.redo.clear();
        self.merge_key = None;
        Ok(dirty)
    }

    /// Like `exec`, but a run of calls with the same `key` is one undo step: dragging a
    /// colour slider makes dozens of edits that should undo together. The step's inverse
    /// is the inverses of the whole run, newest first, so undoing walks back through
    /// every state to the one before the run (even if some edits changed nothing). Call
    /// `seal` to end a run, for instance when the selection changes, so the next edit
    /// starts a new step.
    pub fn exec_merging(&mut self, cmd: Command, key: u64) -> Result<Option<Rect>, DocError> {
        let (inverse, dirty) = self.doc.apply(cmd)?;
        let serial = self.next_serial;
        self.next_serial += 1;
        if self.merge_key == Some(key) && !self.undo.is_empty() {
            let top = self.undo.last_mut().expect("checked non-empty");
            let mut steps = Vec::new();
            for c in [
                inverse,
                std::mem::replace(&mut top.0, Command::Batch(vec![])),
            ] {
                match c {
                    Command::Batch(items) => steps.extend(items),
                    one => steps.push(one),
                }
            }
            top.0 = Command::Batch(steps);
            top.1 = serial; // a new document state, though no new undo entry
        } else {
            self.undo.push((inverse, serial));
        }
        self.redo.clear();
        self.merge_key = Some(key);
        Ok(dirty)
    }

    /// End the current merging run: the next `exec_merging` starts a fresh undo step.
    pub fn seal(&mut self) {
        self.merge_key = None;
    }

    /// Identifies the document's current content among the states of this history:
    /// the serial of the latest edit still applied (0 before any). It is equal after
    /// undoing and redoing back to the same point, and different after undoing and then
    /// making a new edit, even if the history is the same length. Use it to tell whether
    /// a document changed since it was saved.
    pub fn state_id(&self) -> u64 {
        self.undo.last().map_or(0, |(_, serial)| *serial)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<Option<Rect>, DocError> {
        let Some((cmd, serial)) = self.undo.pop() else {
            return Ok(None);
        };
        let (inverse, dirty) = self.doc.apply(cmd)?;
        self.redo.push((inverse, serial));
        self.merge_key = None;
        Ok(dirty)
    }

    /// Take back the whole current run of merged edits as if it never happened: the document
    /// returns to the state before it and there is nothing to redo. Does nothing (and says so
    /// with `None`) unless the top undo step is the run with this `key`.
    pub(crate) fn discard_run(&mut self, key: u64) -> Result<Option<Option<Rect>>, DocError> {
        if self.merge_key != Some(key) || self.undo.is_empty() {
            return Ok(None);
        }
        let (cmd, _) = self.undo.pop().expect("checked non-empty");
        let (_, dirty) = self.doc.apply(cmd)?;
        self.merge_key = None;
        Ok(Some(dirty))
    }

    pub fn redo(&mut self) -> Result<Option<Rect>, DocError> {
        let Some((cmd, serial)) = self.redo.pop() else {
            return Ok(None);
        };
        let (inverse, dirty) = self.doc.apply(cmd)?;
        self.undo.push((inverse, serial));
        self.merge_key = None;
        Ok(dirty)
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self::new()
    }
}
