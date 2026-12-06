//! Zero-dependency built-in geometric/mono vector font, text-to-outlines,
//! text-on-path, and pure-Rust TrueType (`.ttf`) outline extraction.

pub mod builtin_font;
pub mod ttf;

pub use builtin_font::{text_box, text_on_path, text_outlines, text_strokes, TextAlign};
pub use ttf::{TtfError, TtfFont};
