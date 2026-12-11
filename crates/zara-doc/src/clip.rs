//! Copy and paste inside Zara: a self-contained snapshot of some objects that can be put back
//! into any document (also as text, so it can travel through the system clipboard).
//!
//! A clip stores each copied object with its whole subtree and its transform baked to world
//! space, so it lands in the same place whichever layer or group it is pasted into.

use std::collections::{HashMap, HashSet};
use std::fmt;

use kurbo::{Affine, Rect, Vec2};
use serde::{Deserialize, Serialize};

use crate::{Command, DocError, Document, Editor, Kind, Node, ObjId, SubTree};

const FORMAT: &str = "zara-clip";
/// Bumped when the layout changes incompatibly.
pub const CLIP_VERSION: u32 = 1;
/// MIME type used on the system clipboard.
pub const CLIP_MIME: &str = "application/x-zara-clip";
/// A clip bigger than this is refused when read back (it did not come from Zara).
const MAX_NODES: usize = 5_000_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    format: String,
    version: u32,
    /// One entry per copied object: the object and its descendants, pre-order, root first.
    objects: Vec<Vec<Node>>,
}

#[derive(Debug)]
pub enum ClipError {
    /// Not a Zara clip at all.
    NotAClip,
    /// Written by a newer Zara.
    TooNew(u32),
    Corrupt(String),
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClipError::NotAClip => write!(f, "The clipboard does not hold Zara objects"),
            ClipError::TooNew(v) => write!(
                f,
                "These objects were copied by a newer version of Zara (clip format {v})"
            ),
            ClipError::Corrupt(why) => write!(f, "The copied objects are damaged: {why}"),
        }
    }
}

impl std::error::Error for ClipError {}

impl Clip {
    /// Copy `ids` (and everything inside them). Objects inside another copied object are not
    /// copied twice, layers are skipped, and the result keeps the document's paint order
    /// whatever the order of `ids`. `None` if nothing is left to copy.
    pub fn copy(doc: &Document, ids: &[ObjId]) -> Option<Clip> {
        let wanted: HashSet<ObjId> = ids
            .iter()
            .copied()
            .filter(|id| {
                doc.node(*id)
                    .is_some_and(|n| !matches!(n.kind, Kind::Layer { .. }))
            })
            .collect();
        let inside_another = |id: ObjId| {
            let mut cur = doc.node(id).and_then(|n| n.parent);
            while let Some(p) = cur {
                if wanted.contains(&p) {
                    return true;
                }
                cur = doc.node(p).and_then(|n| n.parent);
            }
            false
        };
        // Document order: a pre-order walk of every layer.
        let mut objects = Vec::new();
        let mut stack: Vec<ObjId> = doc.roots().iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(n) = doc.node(id) else { continue };
            if wanted.contains(&id) && !inside_another(id) {
                let mut nodes = doc.preorder(id);
                let world = n
                    .parent
                    .and_then(|p| doc.world_transform(p))
                    .unwrap_or(Affine::IDENTITY);
                nodes[0].transform = world * nodes[0].transform;
                nodes[0].parent = None;
                objects.push(nodes);
            } else {
                stack.extend(n.kind.children().iter().rev().copied());
            }
        }
        if objects.is_empty() {
            None
        } else {
            Some(Clip {
                format: FORMAT.into(),
                version: CLIP_VERSION,
                objects,
            })
        }
    }

    /// Number of copied top-level objects.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Number of objects including everything inside groups.
    pub fn node_count(&self) -> usize {
        self.objects.iter().map(Vec::len).sum()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a clip always serialises")
    }

    /// Read a clip back, checking it is well formed. Never panics on foreign input.
    pub fn from_json(text: &str) -> Result<Clip, ClipError> {
        // Peek at the header first so "not ours" and "too new" get their own messages.
        #[derive(Deserialize)]
        struct Head {
            format: String,
            version: u32,
        }
        let head: Head = serde_json::from_str(text).map_err(|_| ClipError::NotAClip)?;
        if head.format != FORMAT {
            return Err(ClipError::NotAClip);
        }
        if head.version > CLIP_VERSION {
            return Err(ClipError::TooNew(head.version));
        }
        let clip: Clip =
            serde_json::from_str(text).map_err(|e| ClipError::Corrupt(e.to_string()))?;
        clip.validate()?;
        Ok(clip)
    }

    fn validate(&self) -> Result<(), ClipError> {
        let bad = |s: &str| Err(ClipError::Corrupt(s.to_string()));
        if self.objects.is_empty() {
            return bad("no objects");
        }
        if self.node_count() > MAX_NODES {
            return bad("too many objects");
        }
        let finite = |a: &Affine| a.as_coeffs().iter().all(|c| c.is_finite());
        for nodes in &self.objects {
            let Some(root) = nodes.first() else {
                return bad("an empty object");
            };
            if root.parent.is_some() || matches!(root.kind, Kind::Layer { .. }) {
                return bad("an object is not a top-level object");
            }
            let ids: HashMap<ObjId, &Node> = nodes.iter().map(|n| (n.id, n)).collect();
            if ids.len() != nodes.len() {
                return bad("an object id is used twice");
            }
            for n in nodes {
                if !finite(&n.transform) {
                    return bad("a transform is not a number");
                }
                if matches!(n.kind, Kind::Layer { .. }) {
                    return bad("a layer inside an object");
                }
                for c in n.kind.children() {
                    match ids.get(c) {
                        Some(child) if child.parent == Some(n.id) => {}
                        _ => return bad("a group lists a member that is not inside it"),
                    }
                }
                if n.id != root.id {
                    match n.parent.and_then(|p| ids.get(&p)) {
                        Some(p) if p.kind.children().contains(&n.id) => {}
                        _ => return bad("an object is not inside its parent"),
                    }
                }
            }
        }
        // Every id used at most once across the whole clip, so remapping is unambiguous.
        let mut seen = HashSet::new();
        for n in self.objects.iter().flatten() {
            if !seen.insert(n.id) {
                return bad("an object id is used twice");
            }
        }
        Ok(())
    }
}

impl Editor {
    /// Put a clip into `parent` (a layer or group), on top, moved by `offset` in the world.
    /// Everything gets fresh ids. One undo step. Returns the new top-level objects in paint
    /// order and the area to repaint.
    pub fn paste_clip(
        &mut self,
        clip: &Clip,
        parent: ObjId,
        offset: Vec2,
    ) -> Result<(Vec<ObjId>, Option<Rect>), DocError> {
        let pn = self.doc.node(parent).ok_or(DocError::NoSuchNode(parent))?;
        if !pn.kind.is_container() {
            return Err(DocError::NotAContainer(parent));
        }
        // World -> the parent's local space.
        let parent_world = self.doc.world_transform(parent).unwrap_or(Affine::IDENTITY);
        let to_local = if parent_world.determinant().abs() > 1e-12 {
            parent_world.inverse()
        } else {
            Affine::IDENTITY
        };
        let first = pn.kind.children().len();

        let mut roots = Vec::new();
        let mut adds = Vec::new();
        for (k, nodes) in clip.objects.iter().enumerate() {
            let map: HashMap<ObjId, ObjId> =
                nodes.iter().map(|n| (n.id, self.doc.alloc_id())).collect();
            let mut fresh = Vec::with_capacity(nodes.len());
            for (i, n) in nodes.iter().enumerate() {
                let mut n = n.clone();
                n.id = map[&n.id];
                n.parent = if i == 0 {
                    Some(parent)
                } else {
                    n.parent.map(|p| map[&p])
                };
                if let Some(ch) = n.kind.children_mut() {
                    for c in ch.iter_mut() {
                        *c = map[c];
                    }
                }
                if i == 0 {
                    n.transform = to_local * Affine::translate(offset) * n.transform;
                }
                fresh.push(n);
            }
            roots.push(fresh[0].id);
            adds.push(Command::Add {
                parent: Some(parent),
                index: first + k,
                subtree: SubTree { nodes: fresh },
            });
        }
        let dirty = self.exec(Command::Batch(adds))?;
        Ok((roots, dirty))
    }
}
