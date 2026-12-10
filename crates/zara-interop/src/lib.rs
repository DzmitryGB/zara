//! Interchange with other formats. Today: SVG import.

pub mod svg_import;

pub use svg_import::{import_svg, ImportError, ImportOptions, ImportReport, SvgImport};
