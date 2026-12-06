//! Compound 2D vector paths (`Path2D`, `Subpath`, `Segment`) with exact curve retention.

use crate::curve::{CubicBez, LineSeg, NurbsCurve, QuadBez, RationalQuad};
use crate::vec2::{Affine2, BBox, Vec2};

/// Default Hausdorff tolerance when converting exact rational/NURBS curves to cubic Beziers.
pub const DEFAULT_CUBIC_TOL: f64 = 1e-4;

/// A single atomic segment inside a [`Subpath`].
#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Line(LineSeg),
    Quad(QuadBez),
    Cubic(CubicBez),
    Conic(RationalQuad),
    Nurbs(NurbsCurve),
}

impl Segment {
    pub fn start(&self) -> Vec2 {
        match self {
            Self::Line(s) => s.p0,
            Self::Quad(s) => s.p0,
            Self::Cubic(s) => s.p0,
            Self::Conic(s) => s.p0,
            Self::Nurbs(n) => n.control_points.first().copied().unwrap_or(Vec2::ZERO),
        }
    }

    pub fn end(&self) -> Vec2 {
        match self {
            Self::Line(s) => s.p1,
            Self::Quad(s) => s.p2,
            Self::Cubic(s) => s.p3,
            Self::Conic(s) => s.p2,
            Self::Nurbs(n) => n.control_points.last().copied().unwrap_or(Vec2::ZERO),
        }
    }

    pub fn eval(&self, t: f64) -> Vec2 {
        match self {
            Self::Line(s) => s.eval(t),
            Self::Quad(s) => s.eval(t),
            Self::Cubic(s) => s.eval(t),
            Self::Conic(s) => s.eval(t),
            Self::Nurbs(n) => {
                let (u0, u1) = n.domain();
                n.eval(u0 + (u1 - u0) * t)
            }
        }
    }

    pub fn tangent(&self, t: f64) -> Vec2 {
        match self {
            Self::Line(s) => s.deriv().normalized(),
            Self::Quad(s) => s.deriv(t).normalized(),
            Self::Cubic(s) => s.tangent(t),
            Self::Conic(s) => s.deriv(t).normalized(),
            Self::Nurbs(n) => {
                let (u0, u1) = n.domain();
                n.deriv(u0 + (u1 - u0) * t).normalized()
            }
        }
    }

    pub fn to_cubics(&self, tol: f64) -> Vec<CubicBez> {
        match self {
            Self::Line(s) => vec![s.to_cubic()],
            Self::Quad(s) => vec![s.to_cubic()],
            Self::Cubic(s) => vec![*s],
            Self::Conic(s) => s.to_cubics(tol),
            Self::Nurbs(n) => n.to_cubics(tol),
        }
    }

    pub fn length(&self) -> f64 {
        match self {
            Self::Line(s) => s.length(),
            Self::Quad(s) => s.to_cubic().length(),
            Self::Cubic(s) => s.length(),
            Self::Conic(s) => s.to_cubics(DEFAULT_CUBIC_TOL).iter().map(|c| c.length()).sum(),
            Self::Nurbs(n) => n.to_cubics(DEFAULT_CUBIC_TOL).iter().map(|c| c.length()).sum(),
        }
    }

    pub fn signed_area_contrib(&self) -> f64 {
        match self {
            Self::Line(s) => 0.5 * s.p0.cross(s.p1),
            Self::Quad(s) => s.to_cubic().signed_area_contrib(),
            Self::Cubic(s) => s.signed_area_contrib(),
            Self::Conic(s) => s
                .to_cubics(DEFAULT_CUBIC_TOL)
                .iter()
                .map(|c| c.signed_area_contrib())
                .sum(),
            Self::Nurbs(n) => n
                .to_cubics(DEFAULT_CUBIC_TOL)
                .iter()
                .map(|c| c.signed_area_contrib())
                .sum(),
        }
    }

    pub fn bbox(&self) -> BBox {
        match self {
            Self::Line(s) => s.bbox(),
            Self::Quad(s) => s.to_cubic().bbox(),
            Self::Cubic(s) => s.bbox(),
            Self::Conic(s) => s
                .to_cubics(DEFAULT_CUBIC_TOL)
                .iter()
                .fold(BBox::EMPTY, |acc, c| acc.union(c.bbox())),
            Self::Nurbs(n) => n
                .to_cubics(DEFAULT_CUBIC_TOL)
                .iter()
                .fold(BBox::EMPTY, |acc, c| acc.union(c.bbox())),
        }
    }

    pub fn reverse(&self) -> Self {
        match self {
            Self::Line(s) => Self::Line(s.reverse()),
            Self::Quad(s) => Self::Quad(s.reverse()),
            Self::Cubic(s) => Self::Cubic(s.reverse()),
            Self::Conic(s) => Self::Conic(s.reverse()),
            Self::Nurbs(n) => Self::Nurbs(n.reverse()),
        }
    }

    pub fn transform(&self, xf: Affine2) -> Self {
        match self {
            Self::Line(s) => Self::Line(s.transform(xf)),
            Self::Quad(s) => Self::Quad(s.transform(xf)),
            Self::Cubic(s) => Self::Cubic(s.transform(xf)),
            Self::Conic(s) => Self::Conic(s.transform(xf)),
            Self::Nurbs(n) => Self::Nurbs(n.transform(xf)),
        }
    }

    pub fn flatten_into(&self, tol: f64, out: &mut Vec<Vec2>) {
        match self {
            Self::Line(s) => out.push(s.p1),
            Self::Quad(s) => s.to_cubic().flatten_into(tol, out),
            Self::Cubic(s) => s.flatten_into(tol, out),
            Self::Conic(s) => {
                for c in s.to_cubics(tol * 0.5) {
                    c.flatten_into(tol, out);
                }
            }
            Self::Nurbs(n) => {
                for c in n.to_cubics(tol * 0.5) {
                    c.flatten_into(tol, out);
                }
            }
        }
    }
}

/// Optional exact analytic metadata preserved for lossless SVG/DXF export.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PrimitiveHint {
    #[default]
    None,
    Circle {
        center: Vec2,
        radius: f64,
    },
    Ellipse {
        center: Vec2,
        rx: f64,
        ry: f64,
        rot_rad: f64,
    },
    Arc {
        center: Vec2,
        radius: f64,
        start_rad: f64,
        sweep_rad: f64,
    },
}

/// A single continuous open or closed contour composed of exact [`Segment`]s.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Subpath {
    pub segments: Vec<Segment>,
    pub closed: bool,
    pub hint: PrimitiveHint,
}

impl Subpath {
    pub fn new(segments: Vec<Segment>, closed: bool) -> Self {
        Self {
            segments,
            closed,
            hint: PrimitiveHint::None,
        }
    }

    pub fn with_hint(mut self, hint: PrimitiveHint) -> Self {
        self.hint = hint;
        self
    }

    pub fn from_polyline(pts: &[Vec2], closed: bool) -> Self {
        let mut segments = Vec::new();
        for w in pts.windows(2) {
            if w[0].dist_sq(w[1]) > 1e-18 {
                segments.push(Segment::Line(LineSeg::new(w[0], w[1])));
            }
        }
        if closed && pts.len() >= 2 {
            let first = pts[0];
            let last = pts[pts.len() - 1];
            if last.dist_sq(first) > 1e-18 {
                segments.push(Segment::Line(LineSeg::new(last, first)));
            }
        }
        Self::new(segments, closed)
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn start(&self) -> Option<Vec2> {
        self.segments.first().map(Segment::start)
    }

    pub fn end(&self) -> Option<Vec2> {
        self.segments.last().map(Segment::end)
    }

    pub fn length(&self) -> f64 {
        self.segments.iter().map(Segment::length).sum()
    }

    /// Exact signed area (`> 0` for CCW in Y-up / CW in Y-down). Returns `0.0` if open.
    pub fn signed_area(&self) -> f64 {
        if !self.closed || self.segments.is_empty() {
            return 0.0;
        }
        let mut area: f64 = self.segments.iter().map(Segment::signed_area_contrib).sum();
        if let (Some(s), Some(e)) = (self.start(), self.end()) {
            if s.dist_sq(e) > 1e-18 {
                area += 0.5 * e.cross(s);
            }
        }
        area
    }

    pub fn bbox(&self) -> BBox {
        self.segments
            .iter()
            .fold(BBox::EMPTY, |acc, s| acc.union(s.bbox()))
    }

    pub fn reverse(&self) -> Self {
        let segments = self.segments.iter().rev().map(Segment::reverse).collect();
        let hint = match self.hint {
            PrimitiveHint::Arc {
                center,
                radius,
                start_rad,
                sweep_rad,
            } => PrimitiveHint::Arc {
                center,
                radius,
                start_rad: start_rad + sweep_rad,
                sweep_rad: -sweep_rad,
            },
            other => other,
        };
        Self {
            segments,
            closed: self.closed,
            hint,
        }
    }

    pub fn transform(&self, xf: Affine2) -> Self {
        let segments = self.segments.iter().map(|s| s.transform(xf)).collect();
        // Preserve circle/arc hint only on uniform similarity transforms
        let hint = match self.hint {
            PrimitiveHint::Circle { center, radius } => {
                let sx = Vec2::new(xf.m[0], xf.m[1]).length();
                let sy = Vec2::new(xf.m[2], xf.m[3]).length();
                let ortho = (xf.m[0] * xf.m[2] + xf.m[1] * xf.m[3]).abs();
                if (sx - sy).abs() < 1e-9 && ortho < 1e-9 {
                    PrimitiveHint::Circle {
                        center: xf.apply(center),
                        radius: radius * sx,
                    }
                } else {
                    PrimitiveHint::None
                }
            }
            PrimitiveHint::Arc {
                center,
                radius,
                start_rad,
                sweep_rad,
            } => {
                let sx = Vec2::new(xf.m[0], xf.m[1]).length();
                let sy = Vec2::new(xf.m[2], xf.m[3]).length();
                let ortho = (xf.m[0] * xf.m[2] + xf.m[1] * xf.m[3]).abs();
                if (sx - sy).abs() < 1e-9 && ortho < 1e-9 && xf.det() > 0.0 {
                    let rot = xf.m[1].atan2(xf.m[0]);
                    PrimitiveHint::Arc {
                        center: xf.apply(center),
                        radius: radius * sx,
                        start_rad: start_rad + rot,
                        sweep_rad,
                    }
                } else {
                    PrimitiveHint::None
                }
            }
            _ => PrimitiveHint::None,
        };
        Self {
            segments,
            closed: self.closed,
            hint,
        }
    }

    pub fn to_cubics(&self, tol: f64) -> Vec<CubicBez> {
        let mut out = Vec::with_capacity(self.segments.len() * 2);
        for seg in &self.segments {
            out.extend(seg.to_cubics(tol));
        }
        out
    }

    pub fn flatten(&self, tol: f64) -> Vec<Vec2> {
        let Some(first) = self.start() else {
            return Vec::new();
        };
        let mut pts = Vec::with_capacity(self.segments.len() * 8 + 1);
        pts.push(first);
        for seg in &self.segments {
            seg.flatten_into(tol, &mut pts);
        }
        if self.closed && pts.len() >= 2 && pts[0].dist_sq(*pts.last().expect("len>=2")) < 1e-12 {
            pts.pop();
        }
        pts
    }

    /// Evaluate position & unit tangent at normalized arc-length fraction `u` in `[0, 1]`.
    pub fn sample_at_fraction(&self, u: f64) -> (Vec2, Vec2) {
        let cubics = self.to_cubics(DEFAULT_CUBIC_TOL);
        if cubics.is_empty() {
            return (Vec2::ZERO, Vec2::X);
        }
        let lengths: Vec<f64> = cubics.iter().map(|c| c.length()).collect();
        let total: f64 = lengths.iter().sum();
        if total < 1e-12 {
            return (cubics[0].p0, Vec2::X);
        }
        let target = u.clamp(0.0, 1.0) * total;
        let mut acc = 0.0;
        for (c, &len) in cubics.iter().zip(&lengths) {
            if acc + len >= target || len == 0.0 {
                let local = if len > 1e-12 {
                    ((target - acc) / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                // Refine t for uniform arc-length within this cubic via bisection
                let t = invert_cubic_arclen(*c, local * len);
                return (c.eval(t), c.tangent(t));
            }
            acc += len;
        }
        let last = cubics[cubics.len() - 1];
        (last.p3, last.tangent(1.0))
    }
}

fn invert_cubic_arclen(c: CubicBez, target_len: f64) -> f64 {
    let total = c.length();
    if target_len <= 0.0 || total < 1e-12 {
        return 0.0;
    }
    if target_len >= total {
        return 1.0;
    }
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let (left, _) = c.split(mid);
        if left.length() < target_len {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// A compound 2D vector path consisting of one or more [`Subpath`] contours.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path2D {
    pub subpaths: Vec<Subpath>,
}

impl Path2D {
    pub const fn new(subpaths: Vec<Subpath>) -> Self {
        Self { subpaths }
    }

    pub fn from_subpath(sp: Subpath) -> Self {
        Self { subpaths: vec![sp] }
    }

    pub fn is_empty(&self) -> bool {
        self.subpaths.iter().all(Subpath::is_empty)
    }

    pub fn segment_count(&self) -> usize {
        self.subpaths.iter().map(|s| s.segments.len()).sum()
    }

    pub fn closed_count(&self) -> usize {
        self.subpaths.iter().filter(|s| s.closed).count()
    }

    pub fn open_count(&self) -> usize {
        self.subpaths.iter().filter(|s| !s.closed).count()
    }

    pub fn bbox(&self) -> BBox {
        self.subpaths
            .iter()
            .fold(BBox::EMPTY, |acc, s| acc.union(s.bbox()))
    }

    pub fn perimeter(&self) -> f64 {
        self.subpaths.iter().map(Subpath::length).sum()
    }

    /// Net unsigned enclosed area across closed subpaths (accounting for holes).
    pub fn area(&self) -> f64 {
        let signed: f64 = self.subpaths.iter().map(Subpath::signed_area).sum();
        signed.abs()
    }

    pub fn transform(&self, xf: Affine2) -> Self {
        Self {
            subpaths: self.subpaths.iter().map(|s| s.transform(xf)).collect(),
        }
    }

    pub fn extend(&mut self, other: Self) {
        self.subpaths.extend(other.subpaths);
    }
}
