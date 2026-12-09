//! Native file format, v0: a JSON document with a format tag and a version.
//! Nodes are written sorted by id so saves are deterministic.

use std::collections::HashMap;
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::{Document, Node, ObjId};

pub const FORMAT_VERSION: u32 = 0;
const FORMAT_TAG: &str = "zara";

#[derive(Debug)]
pub enum FileError {
    Io(std::io::Error),
    Json(serde_json::Error),
    NotZara,
    /// Written by a newer version of the program.
    Unsupported {
        found: u32,
        supported: u32,
    },
    Corrupt(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "I/O error: {e}"),
            FileError::Json(e) => write!(f, "malformed file: {e}"),
            FileError::NotZara => write!(f, "not a Zara document"),
            FileError::Unsupported { found, supported } => {
                write!(
                    f,
                    "file format v{found} is newer than supported v{supported}"
                )
            }
            FileError::Corrupt(why) => write!(f, "corrupt document: {why}"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        FileError::Io(e)
    }
}

impl From<serde_json::Error> for FileError {
    fn from(e: serde_json::Error) -> Self {
        FileError::Json(e)
    }
}

#[derive(Serialize, Deserialize)]
struct FileDoc {
    format: String,
    version: u32,
    next_id: u64,
    roots: Vec<ObjId>,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

impl Document {
    pub fn save<W: Write>(&self, w: W) -> Result<(), FileError> {
        let mut nodes: Vec<Node> = self.nodes.values().cloned().collect();
        nodes.sort_by_key(|n| n.id);
        let file = FileDoc {
            format: FORMAT_TAG.into(),
            version: FORMAT_VERSION,
            next_id: self.next_id,
            roots: self.roots.clone(),
            nodes,
        };
        serde_json::to_writer(w, &file)?;
        Ok(())
    }

    pub fn load<R: Read>(mut r: R) -> Result<Document, FileError> {
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes)?;
        // Check the header first so a newer file gets a clear error even if
        // its body no longer parses.
        let header: Header = serde_json::from_slice(&bytes).map_err(|_| FileError::NotZara)?;
        if header.format != FORMAT_TAG {
            return Err(FileError::NotZara);
        }
        if header.version > FORMAT_VERSION {
            return Err(FileError::Unsupported {
                found: header.version,
                supported: FORMAT_VERSION,
            });
        }
        let file: FileDoc = serde_json::from_slice(&bytes)?;

        let mut nodes = HashMap::with_capacity(file.nodes.len());
        let mut max_id = 0;
        for n in file.nodes {
            max_id = max_id.max(n.id.0);
            let id = n.id;
            if nodes.insert(id, n).is_some() {
                return Err(FileError::Corrupt(format!("duplicate id {}", id.0)));
            }
        }
        let corrupt = |s: String| Err(FileError::Corrupt(s));
        for (id, n) in &nodes {
            for c in n.kind.children() {
                match nodes.get(c) {
                    Some(cn) if cn.parent == Some(*id) => {}
                    _ => return corrupt(format!("bad child {} of {}", c.0, id.0)),
                }
            }
            match n.parent {
                Some(p) if !nodes.contains_key(&p) => {
                    return corrupt(format!("{} has missing parent", id.0))
                }
                None if !file.roots.contains(id) => {
                    return corrupt(format!("{} is orphaned", id.0))
                }
                _ => {}
            }
        }
        for r in &file.roots {
            if !nodes
                .get(r)
                .is_some_and(|n| matches!(n.kind, crate::Kind::Layer { .. }))
            {
                return corrupt(format!("root {} is not a layer", r.0));
            }
        }

        let mut doc = Document {
            nodes,
            roots: file.roots,
            next_id: file.next_id.max(max_id + 1),
            ..Document::default()
        };
        doc.rebuild_index();
        Ok(doc)
    }

    /// Deterministic serialized form; equal documents give equal bytes.
    pub fn snapshot(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.save(&mut v).expect("serialize to memory");
        v
    }
}
