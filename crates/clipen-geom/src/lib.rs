//! Exact 2D computational geometry kernel for Clipen.
//!
//! Preserves exact lines, quadratic/cubic Beziers, rational quadratic conics
//! (circles, circular/elliptical arcs, parabolas, hyperbolas), and 2D NURBS
//! splines through construction, evaluation, intersection, and conversion.

pub mod curve;
pub mod intersect;
pub mod path;
pub mod primitives;
pub mod vec2;

pub use curve::{CubicBez, LineSeg, NurbsCurve, QuadBez, RationalQuad};
pub use intersect::{
    curve_intersections, min_clearance, path_intersections, CurveHit, PathHit,
};
pub use path::{Path2D, PrimitiveHint, Segment, Subpath};
pub use primitives::{
    arc_3pt, arc_center, arc_continue, circle, circle_3pt, circle_tan_two, conic, curve_cp,
    curve_through, ellipse, ellipse_corners, gear, line, line_bothsides, polygon, polygon_edge,
    polyline, rect, rect_3pt, rect_center, sketch, slot, spiral, squircle, star,
    tangent_line_circles, Arc3PtStyle, PolygonMode, TangentSide,
};
pub use vec2::{Affine2, BBox, Vec2};
