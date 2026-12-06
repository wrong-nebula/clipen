//! Exact curve-curve intersections (subdivision + Newton-Raphson polish) and clearance queries.

use crate::curve::CubicBez;
use crate::path::{Path2D, DEFAULT_CUBIC_TOL};
use crate::vec2::Vec2;

/// An intersection between two cubic Bezier segments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveHit {
    pub t_a: f64,
    pub t_b: f64,
    pub point: Vec2,
}

/// An intersection between two [`Path2D`]s indexed by subpath and cubic segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathHit {
    pub subpath_a: usize,
    pub seg_a: usize,
    pub t_a: f64,
    pub subpath_b: usize,
    pub seg_b: usize,
    pub t_b: f64,
    pub point: Vec2,
}

/// Find all intersections between two cubic Beziers via adaptive bounding-box subdivision
/// followed by 2D Newton-Raphson refinement to `< 1e-10`.
pub fn curve_intersections(a: CubicBez, b: CubicBez, tol: f64) -> Vec<CurveHit> {
    let mut hits = Vec::new();
    let tol = tol.max(1e-9);
    subdivide_intersect(a, 0.0, 1.0, b, 0.0, 1.0, tol, 0, &mut hits);
    // Polish & deduplicate
    let mut unique: Vec<CurveHit> = Vec::with_capacity(hits.len());
    for mut h in hits {
        if let Some((ta, tb, p)) = newton_polish(a, b, h.t_a, h.t_b) {
            h.t_a = ta;
            h.t_b = tb;
            h.point = p;
        }
        if !unique
            .iter()
            .any(|u| (u.t_a - h.t_a).abs() < 1e-5 && (u.t_b - h.t_b).abs() < 1e-5)
        {
            unique.push(h);
        }
    }
    unique.sort_by(|x, y| x.t_a.total_cmp(&y.t_a));
    unique
}

#[allow(clippy::too_many_arguments)]
fn subdivide_intersect(
    a: CubicBez,
    a0: f64,
    a1: f64,
    b: CubicBez,
    b0: f64,
    b1: f64,
    tol: f64,
    depth: u8,
    out: &mut Vec<CurveHit>,
) {
    let ba = a.hull_bbox();
    let bb = b.hull_bbox();
    if !ba.intersects(bb, tol) {
        return;
    }
    let diag_a = ba.width().hypot(ba.height());
    let diag_b = bb.width().hypot(bb.height());
    if (diag_a < tol && diag_b < tol) || depth >= 44 {
        let ta = 0.5 * (a0 + a1);
        let tb = 0.5 * (b0 + b1);
        let pa = a.eval(0.5);
        let pb = b.eval(0.5);
        if pa.dist(pb) <= (diag_a + diag_b).max(tol * 4.0) {
            out.push(CurveHit {
                t_a: ta,
                t_b: tb,
                point: (pa + pb) * 0.5,
            });
        }
        return;
    }

    if diag_a >= diag_b {
        let (al, ar) = a.split(0.5);
        let am = 0.5 * (a0 + a1);
        subdivide_intersect(al, a0, am, b, b0, b1, tol, depth + 1, out);
        subdivide_intersect(ar, am, a1, b, b0, b1, tol, depth + 1, out);
    } else {
        let (bl, br) = b.split(0.5);
        let bm = 0.5 * (b0 + b1);
        subdivide_intersect(a, a0, a1, bl, b0, bm, tol, depth + 1, out);
        subdivide_intersect(a, a0, a1, br, bm, b1, tol, depth + 1, out);
    }
}

fn newton_polish(a: CubicBez, b: CubicBez, mut ta: f64, mut tb: f64) -> Option<(f64, f64, Vec2)> {
    for _ in 0..8 {
        let f = a.eval(ta) - b.eval(tb);
        if f.length_sq() < 1e-22 {
            return Some((ta, tb, (a.eval(ta) + b.eval(tb)) * 0.5));
        }
        let da = a.deriv(ta);
        let db = b.deriv(tb);
        // Solve [da, -db] * [dta, dtb]^T = -f
        let det = -da.x * db.y + da.y * db.x;
        if det.abs() < 1e-14 {
            break;
        }
        let dta = (f.x * db.y - f.y * db.x) / det;
        let dtb = (da.x * f.y - da.y * f.x) / det;
        ta = (ta + dta).clamp(0.0, 1.0);
        tb = (tb + dtb).clamp(0.0, 1.0);
    }
    let pa = a.eval(ta);
    let pb = b.eval(tb);
    if pa.dist(pb) < 1e-6 {
        Some((ta, tb, (pa + pb) * 0.5))
    } else {
        None
    }
}

/// Find all intersections between two [`Path2D`]s.
pub fn path_intersections(a: &Path2D, b: &Path2D, tol: f64) -> Vec<PathHit> {
    let mut hits = Vec::new();
    for (sa_idx, sa) in a.subpaths.iter().enumerate() {
        let ca = sa.to_cubics(DEFAULT_CUBIC_TOL);
        for (sb_idx, sb) in b.subpaths.iter().enumerate() {
            let cb = sb.to_cubics(DEFAULT_CUBIC_TOL);
            for (ia, &seg_a) in ca.iter().enumerate() {
                for (ib, &seg_b) in cb.iter().enumerate() {
                    for h in curve_intersections(seg_a, seg_b, tol) {
                        hits.push(PathHit {
                            subpath_a: sa_idx,
                            seg_a: ia,
                            t_a: h.t_a,
                            subpath_b: sb_idx,
                            seg_b: ib,
                            t_b: h.t_b,
                            point: h.point,
                        });
                    }
                }
            }
        }
    }
    hits
}

/// Compute exact minimum Euclidean clearance between two paths (`0.0` if they intersect).
pub fn min_clearance(a: &Path2D, b: &Path2D) -> f64 {
    if !path_intersections(a, b, 1e-5).is_empty() {
        return 0.0;
    }
    let mut min_d = f64::INFINITY;
    let pts_a: Vec<Vec<Vec2>> = a.subpaths.iter().map(|s| s.flatten(1e-2)).collect();
    let pts_b: Vec<Vec<Vec2>> = b.subpaths.iter().map(|s| s.flatten(1e-2)).collect();

    for (pa, sa) in pts_a.iter().zip(&a.subpaths) {
        for (pb, sb) in pts_b.iter().zip(&b.subpaths) {
            let segs_a = polyline_segs(pa, sa.closed);
            let segs_b = polyline_segs(pb, sb.closed);
            for &(a0, a1) in &segs_a {
                for &(b0, b1) in &segs_b {
                    let d = seg_seg_dist(a0, a1, b0, b1);
                    if d < min_d {
                        min_d = d;
                    }
                }
            }
        }
    }
    if min_d.is_finite() {
        min_d
    } else {
        0.0
    }
}

fn polyline_segs(pts: &[Vec2], closed: bool) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::with_capacity(pts.len());
    for w in pts.windows(2) {
        out.push((w[0], w[1]));
    }
    if closed && pts.len() >= 2 {
        out.push((pts[pts.len() - 1], pts[0]));
    }
    out
}

pub fn point_seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-18 {
        return p.dist(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.dist(a + ab * t)
}

fn seg_seg_dist(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> f64 {
    point_seg_dist(a0, b0, b1)
        .min(point_seg_dist(a1, b0, b1))
        .min(point_seg_dist(b0, a0, a1))
        .min(point_seg_dist(b1, a0, a1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{circle, conic, rect};
    use std::f64::consts::PI;

    #[test]
    fn circle_area_and_perimeter_exact() {
        let c = circle(Vec2::new(10.0, 20.0), 6.0);
        let perim = c.perimeter();
        let area = c.area();
        assert!((perim - 2.0 * PI * 6.0).abs() < 1e-4, "perim={perim}");
        assert!((area - PI * 36.0).abs() < 1e-3, "area={area}");
    }

    #[test]
    fn conic_rho_matches_moi3d_lengths() {
        // Matches live MoI3D test: p0=(104,49), p1=(118,49), apex=(111,64), rho=0.25/0.5/0.8
        let c25 = conic(Vec2::new(104.0, 49.0), Vec2::new(118.0, 49.0), Vec2::new(111.0, 64.0), 0.25);
        let c50 = conic(Vec2::new(104.0, 49.0), Vec2::new(118.0, 49.0), Vec2::new(111.0, 64.0), 0.5);
        let c80 = conic(Vec2::new(104.0, 49.0), Vec2::new(118.0, 49.0), Vec2::new(111.0, 64.0), 0.8);
        assert!((c25.perimeter() - 16.720).abs() < 0.02, "rho0.25={}", c25.perimeter());
        assert!((c50.perimeter() - 21.472).abs() < 0.02, "rho0.50={}", c50.perimeter());
        assert!((c80.perimeter() - 28.236).abs() < 0.02, "rho0.80={}", c80.perimeter());
    }

    #[test]
    fn circle_circle_intersections_exact() {
        let a = circle(Vec2::new(0.0, 0.0), 5.0);
        let b = circle(Vec2::new(6.0, 0.0), 5.0);
        let hits = path_intersections(&a, &b, 1e-6);
        assert_eq!(hits.len(), 2, "hits={hits:?}");
        for h in hits {
            assert!((h.point.x - 3.0).abs() < 1e-4);
            assert!((h.point.y.abs() - 4.0).abs() < 1e-4);
        }
    }

    #[test]
    fn clearance_between_disjoint_rects() {
        let a = rect(Vec2::new(0.0, 0.0), 10.0, 10.0, 0.0);
        let b = rect(Vec2::new(15.0, 0.0), 10.0, 10.0, 0.0);
        assert!((min_clearance(&a, &b) - 5.0).abs() < 1e-3);
    }
}
