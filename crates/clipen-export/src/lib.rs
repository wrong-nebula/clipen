//! Pure-Rust zero-dependency exporters & importers for Clipen:
//! SVGOMG-class SVG, native Adobe Illustrator `.ai` (modern PDF-AI & classic AI8 + `.ai` importer),
//! native vector PDF 1.7, CAD DXF R2000, Forma 2D profile scripts, and JSON manifest.

pub mod ai;
pub mod dxf;
pub mod forma;
pub mod inflate;
pub mod json;
pub mod pdf;
pub mod svg;

pub use ai::{export_ai, export_ai8, import_ai, AiImportError, AiOptions};
pub use dxf::{export_dxf, DxfCurveMode, DxfOptions};
pub use forma::{export_forma_script, FormaOptions};
pub use json::{escape_json_str, export_manifest_json};
pub use pdf::{export_pdf, PdfOptions};
pub use svg::{export_svg, SvgOptions};
