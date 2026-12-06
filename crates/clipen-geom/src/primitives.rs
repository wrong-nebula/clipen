//! Complete MoI3D + Adobe Illustrator 2D drawing primitive constructors.

use std::f64::consts::{PI, TAU};

use crate::curve::{CubicBez, LineSeg, NurbsCurve, RationalQuad};
use crate::path::{Path2D, PrimitiveHint, Segment, Subpath};
use crate::vec2::{Affine2, Vec2};

/// Inscribed vs circumscribed regular polygon construction (MoI3D `Polygon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolygonMode {
    Inscribed,
    Circumscribed,
}

/// 3-point arc ordering (MoI3D `Arc3pt`: `Start, End, On` vs `Start, On, End`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arc3PtStyle {
    StartOnEnd,
    StartEndOn,
}

/// Straight line segment from `p0` to `p1`.
pub fn line(p0: Vec2, p1: Vec2) -> Path2D {
    Path2D::from_subpath(Subpath::new(vec![Segment::Line(LineSeg::new(p0, p1))], false))
}

/// MoI3D `Line` with `bothsides = true`: symmetric line centered at `center` extending to `end`.
pub fn line_bothsides(center: Vec2, end: Vec2) -> Path2D {
    let start = center * 2.0 - end;
    line(start, end)
}

/// Open or closed piecewise linear polyline.
pub fn polyline(pts: &[Vec2], closed: bool) -> Path2D {
    Path2D::from_subpath(Subpath::from_polyline(pts, closed))
}

/// MoI3D `Curve` (control-point NURBS) with optional per-point sharp `corners` (`makecorner`).
pub fn curve_cp(pts: &[Vec2], degree: usize, corners: Option<&[usize]>, closed: bool) -> Path2D {
    if pts.len() < 2 {
        return Path2D::default();
    }
    let mut split_indices = Vec::new();
    if let Some(cs) = corners {
        for &idx in cs {
            if idx > 0 && idx + 1 < pts.len() {
                split_indices.push(idx);
            }
        }
        split_indices.sort_unstable();
        split_indices.dedup();
    }

    if split_indices.is_empty() {
        let mut cp = pts.to_vec();
        if closed && cp.first().zip(cp.last()).is_some_and(|(a, b)| a.dist(*b) > 1e-9) {
            cp.push(cp[0]);
        }
        let nurbs = NurbsCurve::new_clamped(degree, cp, None);
        return Path2D::from_subpath(Subpath::new(vec![Segment::Nurbs(nurbs)], closed));
    }

    // Split at sharp corner control points into joined exact NURBS subcurves (matching MoI3D!)
    let mut segments = Vec::new();
    let mut start = 0usize;
    for idx in split_indices {
        let slice = &pts[start..=idx];
        segments.push(Segment::Nurbs(NurbsCurve::new_clamped(
            degree,
            slice.to_vec(),
            None,
        )));
        start = idx;
    }
    let mut tail = pts[start..].to_vec();
    if closed && tail.last().zip(pts.first()).is_some_and(|(a, b)| a.dist(*b) > 1e-9) {
        tail.push(pts[0]);
    }
    if tail.len() >= 2 {
        segments.push(Segment::Nurbs(NurbsCurve::new_clamped(degree, tail, None)));
    }
    Path2D::from_subpath(Subpath::new(segments, closed))
}

/// MoI3D `InterpCurve` (through-point `C2` spline) with optional sharp `corners`.
pub fn curve_through(pts: &[Vec2], corners: Option<&[usize]>, closed: bool) -> Path2D {
    if pts.len() < 2 {
        return Path2D::default();
    }
    let mut split_indices = Vec::new();
    if let Some(cs) = corners {
        for &idx in cs {
            if idx > 0 && idx + 1 < pts.len() {
                split_indices.push(idx);
            }
        }
        split_indices.sort_unstable();
        split_indices.dedup();
    }
    if split_indices.is_empty() {
        let nurbs = NurbsCurve::through_points(pts, closed);
        return Path2D::from_subpath(Subpath::new(vec![Segment::Nurbs(nurbs)], closed));
    }
    let mut segments = Vec::new();
    let mut start = 0usize;
    for idx in split_indices {
        let nurbs = NurbsCurve::through_points(&pts[start..=idx], false);
        segments.push(Segment::Nurbs(nurbs));
        start = idx;
    }
    let mut tail = pts[start..].to_vec();
    if closed && tail.last().zip(pts.first()).is_some_and(|(a, b)| a.dist(*b) > 1e-9) {
        tail.push(pts[0]);
    }
    if tail.len() >= 2 {
        segments.push(Segment::Nurbs(NurbsCurve::through_points(&tail, false)));
    }
    Path2D::from_subpath(Subpath::new(segments, closed))
}

/// MoI3D `SketchCurve`: RDP simplification followed by smooth cubic spline fit.
pub fn sketch(pts: &[Vec2], tol: f64, closed: bool) -> Path2D {
    if pts.len() < 2 {
        return Path2D::default();
    }
    let simplified = rdp_simplify(pts, tol.max(1e-4));
    curve_through(&simplified, None, closed)
}

fn rdp_simplify(pts: &[Vec2], eps: f64) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let ab = b - a;
    let ab_len = ab.length();
    let mut max_d = 0.0;
    let mut idx = 0usize;
    for (i, &p) in pts.iter().enumerate().skip(1).take(pts.len() - 2) {
        let d = if ab_len < 1e-12 {
            p.dist(a)
        } else {
            (p - a).cross(ab).abs() / ab_len
        };
        if d > max_d {
            max_d = d;
            idx = i;
        }
    }
    if max_d > eps {
        let mut left = rdp_simplify(&pts[..=idx], eps);
        let right = rdp_simplify(&pts[idx..], eps);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

/// Rectangle anchored by top-left corner `origin` (Illustrator default) with optional corner radius `r`.
pub fn rect(origin: Vec2, w: f64, h: f64, r: f64) -> Path2D {
    let w = w.abs();
    let h = h.abs();
    let r = r.max(0.0).min(w * 0.5).min(h * 0.5);
    let x0 = origin.x;
    let y0 = origin.y;
    let x1 = x0 + w;
    let y1 = y0 + h;

    if r < 1e-9 {
        return polyline(
            &[
                Vec2::new(x0, y0),
                Vec2::new(x1, y0),
                Vec2::new(x1, y1),
                Vec2::new(x0, y1),
            ],
            true,
        );
    }

    // Exact rational circular quarter-arcs (`w1 = sqrt(2)/2`) + straight edges
    let w1 = std::f64::consts::FRAC_1_SQRT_2;
    let mut segs = Vec::with_capacity(8);
    if w > 2.0 * r + 1e-9 {
        segs.push(Segment::Line(LineSeg::new(
            Vec2::new(x0 + r, y0),
            Vec2::new(x1 - r, y0),
        )));
    }
    segs.push(Segment::Conic(RationalQuad::new(
        Vec2::new(x1 - r, y0),
        Vec2::new(x1, y0),
        Vec2::new(x1, y0 + r),
        w1,
    )));
    if h > 2.0 * r + 1e-9 {
        segs.push(Segment::Line(LineSeg::new(
            Vec2::new(x1, y0 + r),
            Vec2::new(x1, y1 - r),
        )));
    }
    segs.push(Segment::Conic(RationalQuad::new(
        Vec2::new(x1, y1 - r),
        Vec2::new(x1, y1),
        Vec2::new(x1 - r, y1),
        w1,
    )));
    if w > 2.0 * r + 1e-9 {
        segs.push(Segment::Line(LineSeg::new(
            Vec2::new(x1 - r, y1),
            Vec2::new(x0 + r, y1),
        )));
    }
    segs.push(Segment::Conic(RationalQuad::new(
        Vec2::new(x0 + r, y1),
        Vec2::new(x0, y1),
        Vec2::new(x0, y1 - r),
        w1,
    )));
    if h > 2.0 * r + 1e-9 {
        segs.push(Segment::Line(LineSeg::new(
            Vec2::new(x0, y1 - r),
            Vec2::new(x0, y0 + r),
        )));
    }
    segs.push(Segment::Conic(RationalQuad::new(
        Vec2::new(x0, y0 + r),
        Vec2::new(x0, y0),
        Vec2::new(x0 + r, y0),
        w1,
    )));

    Path2D::from_subpath(Subpath::new(segs, true))
}

/// Rectangle centered at `center` with optional corner radius `r`.
pub fn rect_center(center: Vec2, w: f64, h: f64, r: f64) -> Path2D {
    rect(Vec2::new(center.x - w * 0.5, center.y - h * 0.5), w, h, r)
}

/// MoI3D `Rect3pts`: oriented rectangle defined by base corner `p0`, width point `p1`, and height `h`.
pub fn rect_3pt(p0: Vec2, p1: Vec2, height: f64, r: f64) -> Path2D {
    let d = p1 - p0;
    let w = d.length();
    if w < 1e-12 {
        return Path2D::default();
    }
    let angle = d.angle();
    let base = rect(Vec2::ZERO, w, height.abs(), r);
    let sy = if height < 0.0 { -1.0 } else { 1.0 };
    let xf = Affine2::translate(p0.x, p0.y)
        .then(Affine2::rotate(angle))
        .then(Affine2::scale(1.0, sy));
    base.transform(xf)
}

/// `G2`-continuous superellipse / squircle centered at `center` (`|x/a|^n + |y/b|^n = 1`).
pub fn squircle(center: Vec2, w: f64, h: f64, n: f64) -> Path2D {
    let a = (w * 0.5).max(1e-9);
    let b = (h * 0.5).max(1e-9);
    let exp = 2.0 / n.clamp(1.2, 20.0);
    let steps = 48usize;
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let th = TAU * (i as f64) / (steps as f64);
        let (s, c) = th.sin_cos();
        let x = center.x + a * c.signum() * c.abs().powf(exp);
        let y = center.y + b * s.signum() * s.abs().powf(exp);
        pts.push(Vec2::new(x, y));
    }
    curve_through(&pts, None, true)
}

/// Regular `sides`-gon (MoI3D `Polygon` inscribed or circumscribed).
pub fn polygon(center: Vec2, radius: f64, sides: usize, mode: PolygonMode, rot_rad: f64) -> Path2D {
    let n = sides.max(3);
    let r = match mode {
        PolygonMode::Inscribed => radius,
        PolygonMode::Circumscribed => radius / (PI / (n as f64)).cos(),
    };
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let a = rot_rad + TAU * (i as f64) / (n as f64);
        pts.push(center + Vec2::from_angle(a) * r);
    }
    polyline(&pts, true)
}

/// Regular polygon defined by one edge `p0 -> p1` (MoI3D `PolygonEdge`).
pub fn polygon_edge(p0: Vec2, p1: Vec2, sides: usize, flip: bool) -> Path2D {
    let n = sides.max(3);
    let edge = p1 - p0;
    let len = edge.length();
    if len < 1e-12 {
        return Path2D::default();
    }
    let dir = edge / len;
    let normal = if flip { -dir.perp() } else { dir.perp() };
    let apothem = (len * 0.5) / (PI / (n as f64)).tan();
    let center = (p0 + p1) * 0.5 + normal * apothem;
    let r = center.dist(p0);
    let start_angle = (p0 - center).angle();
    polygon(center, r, n, PolygonMode::Inscribed, start_angle)
}

/// Star polygon (MoI3D `PolygonStar`: `inner_radius = None` uses MoI's classic auto ratio).
pub fn star(
    center: Vec2,
    points: usize,
    r_outer: f64,
    r_inner: Option<f64>,
    rot_rad: f64,
) -> Path2D {
    let n = points.max(3);
    let ri = r_inner.unwrap_or_else(|| {
        // Classic crisp geometric star proportion
        let k = if n >= 5 { 2.0 } else { 1.0 };
        let num = (PI * k / (n as f64)).cos();
        let den = (PI * (k - 1.0) / (n as f64)).cos().max(0.2);
        r_outer * (num / den).abs().clamp(0.28, 0.55)
    });
    let mut pts = Vec::with_capacity(n * 2);
    for i in 0..(n * 2) {
        let a = rot_rad + PI * (i as f64) / (n as f64);
        let r = if i % 2 == 0 { r_outer } else { ri };
        pts.push(center + Vec2::from_angle(a) * r);
    }
    polyline(&pts, true)
}

/// Exact circle represented by 4 rational quadratic arcs (`w1 = sqrt(2)/2`) plus `PrimitiveHint::Circle`.
pub fn circle(center: Vec2, radius: f64) -> Path2D {
    let r = radius.abs();
    let mut sp = exact_elliptical_arc_subpath(center, r, r, 0.0, 0.0, TAU, true);
    sp.hint = PrimitiveHint::Circle { center, radius: r };
    Path2D::from_subpath(sp)
}

/// Exact circle through 3 non-collinear points (MoI3D `Circle3pt`).
pub fn circle_3pt(p1: Vec2, p2: Vec2, p3: Vec2) -> Option<Path2D> {
    let d = 2.0 * (p1.x * (p2.y - p3.y) + p2.x * (p3.y - p1.y) + p3.x * (p1.y - p2.y));
    if d.abs() < 1e-12 {
        return None;
    }
    let p1s = p1.length_sq();
    let p2s = p2.length_sq();
    let p3s = p3.length_sq();
    let ux = (p1s * (p2.y - p3.y) + p2s * (p3.y - p1.y) + p3s * (p1.y - p2.y)) / d;
    let uy = (p1s * (p3.x - p2.x) + p2s * (p1.x - p3.x) + p3s * (p2.x - p1.x)) / d;
    let c = Vec2::new(ux, uy);
    Some(circle(c, c.dist(p1)))
}

/// Apollonius tangent circle of radius `r` externally tangent to two circles `(c1, r1)` and `(c2, r2)`.
pub fn circle_tan_two(
    c1: Vec2,
    r1: f64,
    c2: Vec2,
    r2: f64,
    r: f64,
    pick_side: Vec2,
) -> Option<Path2D> {
    let d1 = r1 + r;
    let d2 = r2 + r;
    let v = c2 - c1;
    let dist = v.length();
    if dist < 1e-12 || dist > d1 + d2 || dist < (d1 - d2).abs() {
        return None;
    }
    let a = (d1 * d1 - d2 * d2 + dist * dist) / (2.0 * dist);
    let h = (d1 * d1 - a * a).max(0.0).sqrt();
    let dir = v / dist;
    let mid = c1 + dir * a;
    let perp = dir.perp() * h;
    let cand1 = mid + perp;
    let cand2 = mid - perp;
    let chosen = if cand1.dist_sq(pick_side) <= cand2.dist_sq(pick_side) {
        cand1
    } else {
        cand2
    };
    Some(circle(chosen, r))
}

/// Exact circular or elliptical arc from center (MoI3D `ArcCenter`).
/// Supports specifying `sweep_rad` OR exact arc `length` (when circular).
pub fn arc_center(
    center: Vec2,
    rx: f64,
    ry: f64,
    rot_rad: f64,
    start_rad: f64,
    sweep_rad: f64,
) -> Path2D {
    let rx = rx.abs();
    let ry = ry.abs();
    let mut sp = exact_elliptical_arc_subpath(center, rx, ry, rot_rad, start_rad, sweep_rad, false);
    if (rx - ry).abs() < 1e-9 && rot_rad.abs() < 1e-9 {
        sp.hint = PrimitiveHint::Arc {
            center,
            radius: rx,
            start_rad,
            sweep_rad,
        };
    }
    Path2D::from_subpath(sp)
}

/// Exact 3-point circular arc (MoI3D `Arc3pt`: supports both `StartOnEnd` and `StartEndOn`).
pub fn arc_3pt(p1: Vec2, p2: Vec2, p3: Vec2, style: Arc3PtStyle) -> Option<Path2D> {
    let (start, on, end) = match style {
        Arc3PtStyle::StartOnEnd => (p1, p2, p3),
        Arc3PtStyle::StartEndOn => (p1, p3, p2),
    };
    let d = 2.0 * (start.x * (on.y - end.y) + on.x * (end.y - start.y) + end.x * (start.y - on.y));
    if d.abs() < 1e-12 {
        return Some(line(start, end));
    }
    let s1 = start.length_sq();
    let s2 = on.length_sq();
    let s3 = end.length_sq();
    let center = Vec2::new(
        (s1 * (on.y - end.y) + s2 * (end.y - start.y) + s3 * (start.y - on.y)) / d,
        (s1 * (end.x - on.x) + s2 * (start.x - end.x) + s3 * (on.x - start.x)) / d,
    );
    let r = center.dist(start);
    let a0 = (start - center).angle();
    let am = (on - center).angle();
    let a1 = (end - center).angle();
    let ccw_m = (am - a0).rem_euclid(TAU);
    let ccw_1 = (a1 - a0).rem_euclid(TAU);
    let sweep = if ccw_m < ccw_1 { ccw_1 } else { ccw_1 - TAU };
    Some(arc_center(center, r, r, 0.0, a0, sweep))
}

/// Tangent-continuous arc starting at `start` with tangent `tangent` and ending at `end` (MoI3D `ArcContinue`).
pub fn arc_continue(start: Vec2, tangent: Vec2, end: Vec2) -> Path2D {
    let t = tangent.normalized();
    let chord = end - start;
    let chord_len_sq = chord.length_sq();
    if chord_len_sq < 1e-15 || t.length_sq() < 1e-15 {
        return line(start, end);
    }
    let normal = t.perp();
    let denom = 2.0 * chord.dot(normal);
    if denom.abs() < 1e-12 {
        return line(start, end);
    }
    let signed_r = chord_len_sq / denom;
    let center = start + normal * signed_r;
    let r = signed_r.abs();
    let a0 = (start - center).angle();
    let a1 = (end - center).angle();
    let mut sweep = (a1 - a0).rem_euclid(TAU);
    if signed_r < 0.0 {
        sweep -= TAU;
    }
    arc_center(center, r, r, 0.0, a0, sweep)
}

/// Exact ellipse centered at `center` with semi-axes `rx`, `ry` and rotation `rot_rad`.
pub fn ellipse(center: Vec2, rx: f64, ry: f64, rot_rad: f64) -> Path2D {
    let rx = rx.abs();
    let ry = ry.abs();
    let mut sp = exact_elliptical_arc_subpath(center, rx, ry, rot_rad, 0.0, TAU, true);
    sp.hint = PrimitiveHint::Ellipse {
        center,
        rx,
        ry,
        rot_rad,
    };
    Path2D::from_subpath(sp)
}

/// Exact ellipse inscribed inside bounding corners `p0` and `p1` (MoI3D `EllipseCorner`).
pub fn ellipse_corners(p0: Vec2, p1: Vec2) -> Path2D {
    let center = (p0 + p1) * 0.5;
    let rx = (p1.x - p0.x).abs() * 0.5;
    let ry = (p1.y - p0.y).abs() * 0.5;
    ellipse(center, rx, ry, 0.0)
}

/// Exact MoI3D `Conic` from endpoints `p0`, `p1`, tangent intersection `apex`, and `rho` in `(0, 1)`.
pub fn conic(p0: Vec2, p1: Vec2, apex: Vec2, rho: f64) -> Path2D {
    let rq = RationalQuad::from_rho(p0, p1, apex, rho);
    Path2D::from_subpath(Subpath::new(vec![Segment::Conic(rq)], false))
}

/// MoI3D Flat 2D Archimedean / Tapered Spiral (`Helix` with `FlatSpiral`).
pub fn spiral(center: Vec2, r0: f64, r1: f64, turns: f64, reverse: bool) -> Path2D {
    let turns = turns.abs().max(0.05);
    let samples = ((turns * 24.0).ceil() as usize).max(16);
    let dir = if reverse { -1.0 } else { 1.0 };
    let mut pts = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let u = (i as f64) / (samples as f64);
        let r = r0 + (r1 - r0) * u;
        let a = dir * turns * TAU * u;
        pts.push(center + Vec2::from_angle(a) * r);
    }
    curve_through(&pts, None, false)
}

/// Precision involute spur gear profile centered at `center`.
pub fn gear(center: Vec2, teeth: usize, module: f64, pressure_deg: f64) -> Path2D {
    let z = teeth.max(6);
    let m = module.max(0.1);
    let alpha = pressure_deg.clamp(10.0, 30.0).to_radians();
    let r_pitch = 0.5 * m * (z as f64);
    let r_base = r_pitch * alpha.cos();
    let r_add = r_pitch + m;
    let r_ded = (r_pitch - 1.25 * m).max(m * 0.5);

    let inv_alpha = alpha.tan() - alpha;
    let half_tooth = PI / (2.0 * z as f64) + inv_alpha;
    let mut pts = Vec::with_capacity(z * 14);

    for i in 0..z {
        let base_a = TAU * (i as f64) / (z as f64);
        let root_half = PI / (z as f64) * 0.45;
        pts.push(center + Vec2::from_angle(base_a - root_half) * r_ded);

        // Rising involute flank (4 samples)
        let r_start = r_base.max(r_ded);
        for s in 0..=4 {
            let r = r_start + (r_add - r_start) * (f64::from(s) / 4.0);
            let phi = (r_base / r).clamp(-1.0, 1.0).acos();
            let inv = phi.tan() - phi;
            let a = base_a - half_tooth + inv;
            pts.push(center + Vec2::from_angle(a) * r);
        }
        // Falling involute flank (4 samples)
        for s in (0..=4).rev() {
            let r = r_start + (r_add - r_start) * (f64::from(s) / 4.0);
            let phi = (r_base / r).clamp(-1.0, 1.0).acos();
            let inv = phi.tan() - phi;
            let a = base_a + half_tooth - inv;
            pts.push(center + Vec2::from_angle(a) * r);
        }
        pts.push(center + Vec2::from_angle(base_a + root_half) * r_ded);
    }
    polyline(&pts, true)
}

/// Build an exact rational-quadratic elliptical arc subpath (each chunk <= 90 degrees).
fn exact_elliptical_arc_subpath(
    center: Vec2,
    rx: f64,
    ry: f64,
    rot_rad: f64,
    start_rad: f64,
    sweep_rad: f64,
    closed: bool,
) -> Subpath {
    let sweep = if closed {
        TAU
    } else {
        sweep_rad.clamp(-TAU, TAU)
    };
    let n_segs = ((sweep.abs() / (PI * 0.5)).ceil() as usize).clamp(1, 4);
    let dth = sweep / (n_segs as f64);
    let half = dth * 0.5;
    let w1 = half.cos();
    let xf = Affine2::translate(center.x, center.y)
        .then(Affine2::rotate(rot_rad))
        .then(Affine2::scale(rx, ry));

    let mut segs = Vec::with_capacity(n_segs);
    for i in 0..n_segs {
        let a0 = start_rad + dth * (i as f64);
        let a1 = a0 + dth;
        let am = a0 + half;
        let p0 = Vec2::from_angle(a0);
        let p2 = Vec2::from_angle(a1);
        let apex_r = if w1.abs() > 1e-12 { 1.0 / w1 } else { 1.0 };
        let p1 = Vec2::from_angle(am) * apex_r;
        let rq = RationalQuad::new(p0, p1, p2, w1).transform(xf);
        segs.push(Segment::Conic(rq));
    }
    Subpath::new(segs, closed)
}

/// Helper for building a clean single cubic Bezier curve.
pub fn cubic_path(c: CubicBez) -> Path2D {
    Path2D::from_subpath(Subpath::new(vec![Segment::Cubic(c)], false))
}

/// Exact CNC obround slot with semicircular endcaps of diameter `width` centered at `p0` and `p1`.
pub fn slot(p0: Vec2, p1: Vec2, width: f64) -> Path2D {
    let r = (width * 0.5).abs();
    if r < 1e-9 {
        return line(p0, p1);
    }
    let d = p1 - p0;
    let len = d.length();
    if len < 1e-9 {
        return circle(p0, r);
    }
    let dir = d / len;
    let norm = dir.perp();
    let angle = dir.angle();

    let a_start = p0 + norm * r;
    let a_end = p1 + norm * r;
    let b_start = p1 - norm * r;
    let b_end = p0 - norm * r;

    let cap1 = exact_elliptical_arc_subpath(p1, r, r, 0.0, angle + PI * 0.5, -PI, false);
    let cap0 = exact_elliptical_arc_subpath(p0, r, r, 0.0, angle - PI * 0.5, -PI, false);

    let mut segs = Vec::with_capacity(6);
    segs.push(Segment::Line(LineSeg::new(a_start, a_end)));
    segs.extend(cap1.segments);
    segs.push(Segment::Line(LineSeg::new(b_start, b_end)));
    segs.extend(cap0.segments);
    Path2D::from_subpath(Subpath::new(segs, true))
}

/// Which common tangent line to compute between two circles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentSide {
    OuterLeft,
    OuterRight,
    InnerLeft,
    InnerRight,
}

/// Exact analytic common tangent line between two circles `(c1, r1)` and `(c2, r2)`.
pub fn tangent_line_circles(
    c1: Vec2,
    r1: f64,
    c2: Vec2,
    r2: f64,
    side: TangentSide,
) -> Option<Path2D> {
    let r1 = r1.abs();
    let r2 = r2.abs();
    let d_vec = c2 - c1;
    let d = d_vec.length();
    if d < 1e-9 {
        return None;
    }
    let base_angle = d_vec.angle();
    let (dr, sign, r2_sign) = match side {
        TangentSide::OuterLeft => (r1 - r2, 1.0, 1.0),
        TangentSide::OuterRight => (r1 - r2, -1.0, 1.0),
        TangentSide::InnerLeft => (r1 + r2, 1.0, -1.0),
        TangentSide::InnerRight => (r1 + r2, -1.0, -1.0),
    };
    let ratio = dr / d;
    if ratio.abs() > 1.0 + 1e-9 {
        return None;
    }
    let alpha = ratio.clamp(-1.0, 1.0).acos();
    let n_angle = base_angle + sign * alpha;
    let n1 = Vec2::from_angle(n_angle);
    let p1 = c1 + n1 * r1;
    let p2 = c2 + n1 * (r2 * r2_sign);
    Some(line(p1, p2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_area_and_tangent_line_exact() {
        let s = slot(Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0), 12.0);
        let expected_area = 40.0 * 12.0 + PI * 36.0;
        let got_area = s.subpaths[0].signed_area().abs();
        assert!(
            (got_area - expected_area).abs() < 0.05,
            "slot area expected {expected_area:.3}, got {got_area:.3}"
        );

        let c1 = Vec2::new(0.0, 0.0);
        let c2 = Vec2::new(50.0, 10.0);
        for side in [
            TangentSide::OuterLeft,
            TangentSide::OuterRight,
            TangentSide::InnerLeft,
            TangentSide::InnerRight,
        ] {
            let tl = tangent_line_circles(c1, 15.0, c2, 8.0, side).expect("tangent exists");
            let sp = &tl.subpaths[0];
            let p1 = sp.start().unwrap();
            let p2 = sp.end().unwrap();
            assert!((p1.dist(c1) - 15.0).abs() < 1e-9);
            assert!((p2.dist(c2) - 8.0).abs() < 1e-9);
            let dir = (p2 - p1).normalized();
            assert!(dir.dot((p1 - c1).normalized()).abs() < 1e-9);
            assert!(dir.dot((p2 - c2).normalized()).abs() < 1e-9);
        }
    }
}
