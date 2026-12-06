//! Zero-GPU pure-Rust analytical-AA software rasterizer, PNG encoder, and 4-panel visual audit sheet.

pub mod audit;
pub mod png;
pub mod raster;

pub use audit::render_audit_sheet;
pub use png::encode_png;
pub use raster::{render_document, RgbaImage};
