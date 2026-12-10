//! Layer helpers for the layers panel: listing, adding, removing and reordering.

use crate::{Command, DocError, Document, Editor, Kind, Node, ObjId, SubTree};

/// What the layers panel shows for one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerInfo {
    pub id: ObjId,
    /// The layer's name, or "Layer N" (N counts from the bottom) if it has none.
    pub name: String,
    pub visible: bool,
    /// Direct children (shapes and groups).
    pub count: usize,
}

impl Document {
    /// Layers in paint order: the first is at the bottom.
    pub fn layers(&self) -> Vec<LayerInfo> {
        self.roots()
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let n = self.node(*id)?;
                Some(LayerInfo {
                    id: *id,
                    name: n.name.clone().unwrap_or_else(|| format!("Layer {}", i + 1)),
                    visible: n.visible,
                    count: n.kind.children().len(),
                })
            })
            .collect()
    }

    /// Move a layer up (`delta` > 0, towards the top of the paint order) or down, clamped
    /// to the ends. `None` if it would not move.
    pub fn move_layer_command(&self, id: ObjId, delta: i32) -> Option<Command> {
        let from = self.roots().iter().position(|r| *r == id)?;
        let last = self.roots().len() - 1;
        let to = (from as i64 + delta as i64).clamp(0, last as i64) as usize;
        (to != from).then_some(Command::Move {
            id,
            parent: None,
            index: to,
        })
    }

    /// Delete a layer and everything on it. `None` for the only layer, which can't go.
    pub fn remove_layer_command(&self, id: ObjId) -> Option<Command> {
        (self.roots().len() > 1 && self.roots().contains(&id)).then_some(Command::Remove { id })
    }
}

impl Editor {
    /// Add an empty layer on top, named "Layer N" with the first N not already used.
    pub fn add_layer(&mut self) -> Result<ObjId, DocError> {
        let taken: Vec<String> = self.doc.layers().into_iter().map(|l| l.name).collect();
        let name = (self.doc.roots().len() + 1..)
            .map(|n| format!("Layer {n}"))
            .find(|n| !taken.contains(n))
            .expect("an unused name exists");
        let id = self.doc.alloc_id();
        let mut node = Node::new(id, Kind::Layer { children: vec![] });
        node.name = Some(name);
        let index = self.doc.roots().len();
        self.exec(Command::Add {
            parent: None,
            index,
            subtree: SubTree::single(node),
        })?;
        Ok(id)
    }
}
