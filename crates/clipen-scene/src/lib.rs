//! Scene graph, Illustrator/CAD artboard, multi-layer appearance stack,
//! OKLCH/Perceptual/Freeform gradients, 16 blend modes, deterministic lint diff,
//! and O(1) Copy-on-Write transactional [`Session`].

pub mod color;
pub mod document;
pub mod session;

pub use color::{BlendMode, Color, FreeformPoint, GradientInterp, GradientStop, Paint};
pub use document::{
    Artboard, CoordSystem, Document, FillRule, OriginMode, RepairReport, Shape, StrokeAlign,
    StrokeStyle, Units,
};
pub use session::{Session, SessionError};
