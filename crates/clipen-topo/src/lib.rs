//! 2D planar topology, MoI3D curve editing/fillets/offsets/flow/arrays,
//! Illustrator warps/brushes/variable-width strokes/arrowheads/repeats/scribble/dimensions,
//! 10-mode Pathfinder booleans, and deterministic lint.

pub mod boolean;
pub mod brush;
pub mod edit;
pub mod fillet;
pub mod lint;
pub mod offset;
pub mod warp;

pub use boolean::{boolean_op, BooleanOp};
pub use brush::{
    brush_art, brush_calligraphic, brush_scatter, build_arrowhead, callout_leader, centermark,
    corner_aligned_dash, dim_angle, dim_linear, dim_radial, repeat_grid, scribble_fill,
    symmetry_repeat, transform_each, tweak_path, variable_width_stroke, ArrowStyle, FlipMode,
    TileType, WidthStop,
};
pub use edit::{
    array_circular, array_curve, array_dir, array_grid, blend_steps, extend_by_dist,
    extend_mutual, flow, hatch, join_paths, pucker_bloat, rebuild, roughen, separate_path,
    simplify, smooth, trim_path, zig_zag, ArrayCurveMode, ArrayCurveRot, ArrayDirMode,
    CircularAngleMode, RebuildMode, TrimKeep,
};
pub use fillet::{
    blend_curves, chamfer, fillet, BlendContinuity, CornerSelector, FilletShape,
};
pub use lint::{audit_path, PathAudit};
pub use offset::{expand_stroke, inset, offset_curve, CapStyle, JoinStyle, OffsetOptions};
pub use warp::{warp_path, WarpAxis, WarpOptions, WarpStyle};
