//! Document core (M1): scene graph with stable object IDs, styles,
//! command-based undo/redo, R-tree hit testing and the native file format.

pub mod arrange;
pub mod base64;
pub mod boolean;
mod clip;
mod command;
mod doc;
mod file;
pub mod fillrule;
pub mod geom;
mod group;
pub mod handles;
mod image;
mod layers;
mod model;
pub mod nodes;
mod pathops;
pub mod pen;
mod scene;
mod selection;
pub mod snap;
pub mod svg;
pub mod textsession;
pub mod tools;

pub use clip::{Clip, ClipError, CLIP_MIME, CLIP_VERSION};
pub use command::{Command, Editor, SubTree};
pub use doc::{DocError, Document};
pub use file::{FileError, FORMAT_VERSION};
pub use image::{ImageData, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE};
pub use layers::LayerInfo;
pub use model::{
    Cap, Dash, GradientStop, Join, Kind, Node, ObjId, Paint, Stroke, Style, Transparency,
    TransparencyMode,
};
pub use scene::{build_scene, resolve_transparency, scene_object};
pub use selection::{PressAction, RectMode, Selection};

pub use kurbo;
