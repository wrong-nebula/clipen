//! Pure-Rust zero-dependency exporters & importers for Clipen:
//! SVGOMG-class SVG + pure-Rust SVG importer, native Adobe Illustrator `.ai` (modern PDF-AI &
//! classic AI8 + `.ai` importer), native vector PDF 1.7 with vector shadings, CAD DXF R2000,
//! Forma 2D profile scripts, and JSON manifest.

pub mod ai;
pub mod dxf;
pub mod forma;
pub mod inflate;
pub mod json;
pub mod pdf;
pub mod pdf_shading;
pub mod svg;
pub mod svg_import;
pub mod trace;

pub use ai::{export_ai, export_ai8, import_ai, AiImportError, AiOptions};
pub use dxf::{export_dxf, DxfCurveMode, DxfOptions};
pub use forma::{export_forma_script, FormaOptions};
pub use json::{escape_json_str, export_manifest_json};
pub use pdf::{export_pdf, PdfOptions};
pub use svg::{export_svg, SvgOptions};
pub use svg_import::{import_svg, SvgImportError};
pub use trace::{decode_png, trace_png, DecodedPng, TraceError, TraceOptions};
