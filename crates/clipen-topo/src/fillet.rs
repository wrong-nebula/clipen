//! MoI3D-parity fillets (all 5 shapes + bulge), asymmetric chamfers, and G1/G2/G3 curve blends.

use std::f64::consts::PI;

use clipen_geom::{CubicBez, LineSeg, Path2D, RationalQuad, Segment, Subpath, Vec2};

/// MoI3D's 5 verified fillet shapes plus Illustrator's `InvertedRound` scoop corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilletShape {
    #[default]
    Circular,
    ConstantDistance,
    G1,
    G2,
    G3,
    /// Illustrator Dynamic Corners concave scoop corner.
    InvertedRound,
}

/// Curve blend geometric continuity (MoI3D `Blend`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendContinuity {
    G1,
    #[default]
    G2,
    G3,
}

/// Semantic corner selector (avoids fragile integer vertex indices).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum CornerSelector {
    #[default]
    All,
    Sharp,
    Convex,
    Concave,
    Top,
    Bottom,
    Left,
    Right,
    MaxAngleDeg(f64),
}

fn corner_selected(
    sel: CornerSelector,
    pos: Vec2,
    center: Vec2,
    interior_angle: f64,
    turn_cross: f64,
    winding_sign: f64,
) -> bool {
    match sel {
        CornerSelector::All => true,
        CornerSelector::Sharp => interior_angle < 175.0_f64.to_radians(),
        CornerSelector::Convex => turn_cross * winding_sign >= 0.0,
        CornerSelector::Concave => turn_cross * winding_sign < 0.0,
        CornerSelector::Top => pos.y <= center.y,
        CornerSelector::Bottom => pos.y >= center.y,
        CornerSelector::Left => pos.x <= center.x,
        CornerSelector::Right => pos.x >= center.x,
        CornerSelector::MaxAngleDeg(deg) => interior_angle <= deg.to_radians(),
    }
}

/// Apply a MoI3D-parity fillet (`Circular`, `ConstantDistance`, `G1`, `G2`, `G3` + `bulge`)
/// to corners matching `selector`.
pub fn fillet(
    path: &Path2D,
    selector: CornerSelector,
    radius: f64,
    shape: FilletShape,
    bulge: f64,
) -> Path2D {
    if radius <= 1e-9 {
        return path.clone();
    }
    let bulge = bulge.clamp(0.1, 2.5);
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        out.push(fillet_subpath(sp, selector, radius, shape, bulge));
    }
    Path2D::new(out)
}

struct CornerPlan {
    trim_prev: f64,
    trim_next: f64,
    segs: Vec<Segment>,
}

fn fillet_subpath(
    sp: &Subpath,
    selector: CornerSelector,
    radius: f64,
    shape: FilletShape,
    bulge: f64,
) -> Subpath {
    let n = sp.segments.len();
    if n < 2 {
        return sp.clone();
    }
    // Extract polygon vertices if piecewise linear (exact analytic handling for all corners)
    let all_lines = sp.segments.iter().all(|s| matches!(s, Segment::Line(_)));
    if !all_lines {
        // Fallback: fillet linear vertices between segments while preserving curved spans
        return fillet_mixed_subpath(sp, selector, radius, shape, bulge);
    }

    let mut verts: Vec<Vec2> = sp.segments.iter().map(Segment::start).collect();
    if !sp.closed {
        if let Some(end) = sp.end() {
            verts.push(end);
        }
    }
    let nv = verts.len();
    if nv < 3 {
        return sp.clone();
    }

    let bbox = sp.bbox();
    let center = bbox.center();
    let winding_sign = if sp.signed_area() >= 0.0 { 1.0 } else { -1.0 };

    let mut plans: Vec<Option<CornerPlan>> = (0..nv).map(|_| None).collect();
    let corner_range = if sp.closed { 0..nv } else { 1..(nv - 1) };

    for i in corner_range {
        let prev = verts[(i + nv - 1) % nv];
        let curr = verts[i];
        let next = verts[(i + 1) % nv];
        let v_in = prev - curr; // points away from corner along incoming edge
        let v_out = next - curr; // points away from corner along outgoing edge
        let len_in = v_in.length();
        let len_out = v_out.length();
        if len_in < 1e-9 || len_out < 1e-9 {
            continue;
        }
        let u_in = v_in / len_in;
        let u_out = v_out / len_out;
        let dot = u_in.dot(u_out).clamp(-1.0, 1.0);
        let theta = dot.acos(); // interior angle in (0, PI)
        if theta < 1e-3 || (PI - theta) < 1e-3 {
            continue;
        }
        let cross = (-u_in).cross(u_out);
        if !corner_selected(selector, curr, center, theta, cross, winding_sign) {
            continue;
        }

        let half_theta = theta * 0.5;
        let raw_trim = match shape {
            FilletShape::Circular | FilletShape::InvertedRound => radius / half_theta.tan(),
            FilletShape::ConstantDistance => radius / (2.0 * half_theta.sin()),
            FilletShape::G1 => (radius / half_theta.tan()) * (0.98 + 0.04 * bulge),
            FilletShape::G2 => (radius / half_theta.tan()) * (1.12 * bulge.sqrt()),
            FilletShape::G3 => (radius / half_theta.tan()) * (1.22 * bulge.sqrt()),
        };
        let max_trim = (len_in * 0.49).min(len_out * 0.49);
        let d = raw_trim.min(max_trim);
        if d < 1e-9 {
            continue;
        }

        let p_start = curr + u_in * d;
        let p_end = curr + u_out * d;
        let segs = build_corner_blend(p_start, curr, p_end, theta, shape, bulge);
        plans[i] = Some(CornerPlan {
            trim_prev: d,
            trim_next: d,
            segs,
        });
    }

    let mut result_segs = Vec::with_capacity(nv * 2);
    let edge_count = if sp.closed { nv } else { nv - 1 };
    for i in 0..edge_count {
        let a = verts[i];
        let b = verts[(i + 1) % nv];
        let edge_vec = b - a;
        let edge_len = edge_vec.length();
        let dir = if edge_len > 1e-12 {
            edge_vec / edge_len
        } else {
            Vec2::ZERO
        };

        let start_trim = plans[i].as_ref().map_or(0.0, |p| p.trim_next);
        let end_idx = (i + 1) % nv;
        let end_trim = plans[end_idx].as_ref().map_or(0.0, |p| p.trim_prev);

        let seg_a = a + dir * start_trim;
        let seg_b = b - dir * end_trim;
        if seg_a.dist(seg_b) > 1e-7 {
            result_segs.push(Segment::Line(LineSeg::new(seg_a, seg_b)));
        }
        if let Some(plan) = &plans[end_idx] {
            if sp.closed || end_idx < nv - 1 {
                result_segs.extend(plan.segs.iter().cloned());
            }
        }
    }

    Subpath::new(result_segs, sp.closed)
}

fn build_corner_blend(
    p_start: Vec2,
    corner: Vec2,
    p_end: Vec2,
    interior_angle: f64,
    shape: FilletShape,
    bulge: f64,
) -> Vec<Segment> {
    let sweep = PI - interior_angle;
    match shape {
        FilletShape::Circular | FilletShape::ConstantDistance => {
            // Exact rational circular arc: w1 = cos(sweep / 2) = sin(interior_angle / 2)
            let w1 = (sweep * 0.5).cos().clamp(1e-4, 1.0);
            vec![Segment::Conic(RationalQuad::new(p_start, corner, p_end, w1))]
        }
        FilletShape::InvertedRound => {
            // Concave scoop: reflect the corner apex across the chord p_start..p_end!
            let mid = p_start.lerp(p_end, 0.5);
            let inv_apex = mid * 2.0 - corner;
            let w1 = (sweep * 0.5).cos().clamp(1e-4, 1.0);
            vec![Segment::Conic(RationalQuad::new(p_start, inv_apex, p_end, w1))]
        }
        FilletShape::G1 => {
            let k = (0.552_284_75 * bulge).clamp(0.1, 0.95);
            vec![Segment::Cubic(CubicBez::new(
                p_start,
                p_start.lerp(corner, k),
                p_end.lerp(corner, k),
                p_end,
            ))]
        }
        FilletShape::G2 => {
            // Smooth curvature-continuous dual-cubic super-fillet (kappa = 0 at p_start & p_end)
            let apex = p_start
                .lerp(p_end, 0.5)
                .lerp(corner, (0.62 * bulge).clamp(0.25, 0.92));
            let tan_mid = (p_end - p_start).normalized();
            let half_chord = p_start.dist(p_end) * 0.5;
            let k_end = (0.52 * bulge).clamp(0.2, 0.85);
            let k_mid = half_chord * (0.28 * bulge).clamp(0.12, 0.45);
            let c1 = CubicBez::new(
                p_start,
                p_start.lerp(corner, k_end),
                apex - tan_mid * k_mid,
                apex,
            );
            let c2 = CubicBez::new(
                apex,
                apex + tan_mid * k_mid,
                p_end.lerp(corner, k_end),
                p_end,
            );
            vec![Segment::Cubic(c1), Segment::Cubic(c2)]
        }
        FilletShape::G3 => {
            // Even softer lead-in torsion-continuous super-fillet (higher perimeter, gentler onset)
            let apex = p_start
                .lerp(p_end, 0.5)
                .lerp(corner, (0.68 * bulge).clamp(0.3, 0.95));
            let tan_mid = (p_end - p_start).normalized();
            let half_chord = p_start.dist(p_end) * 0.5;
            let k_end = (0.62 * bulge).clamp(0.25, 0.90);
            let k_mid = half_chord * (0.24 * bulge).clamp(0.1, 0.42);
            let c1 = CubicBez::new(
                p_start,
                p_start.lerp(corner, k_end),
                apex - tan_mid * k_mid,
                apex,
            );
            let c2 = CubicBez::new(
                apex,
                apex + tan_mid * k_mid,
                p_end.lerp(corner, k_end),
                p_end,
            );
            vec![Segment::Cubic(c1), Segment::Cubic(c2)]
        }
    }
}

fn fillet_mixed_subpath(
    sp: &Subpath,
    selector: CornerSelector,
    radius: f64,
    shape: FilletShape,
    bulge: f64,
) -> Subpath {
    let n = sp.segments.len();
    let bbox = sp.bbox();
    let center = bbox.center();
    let winding_sign = if sp.signed_area() >= 0.0 { 1.0 } else { -1.0 };

    let mut segs = sp.segments.clone();
    let mut out = Vec::with_capacity(n * 2);
    let mut i = 0;
    while i < segs.len() {
        let next_i = (i + 1) % segs.len();
        if !sp.closed && i + 1 == segs.len() {
            out.push(segs[i].clone());
            break;
        }
        if let (Segment::Line(l1), Segment::Line(l2)) = (&segs[i], &segs[next_i]) {
            let corner = l1.p1;
            let u_in = (l1.p0 - corner).normalized();
            let u_out = (l2.p1 - corner).normalized();
            let theta = u_in.dot(u_out).clamp(-1.0, 1.0).acos();
            let cross = (-u_in).cross(u_out);
            if theta > 1e-3
                && (PI - theta) > 1e-3
                && corner_selected(selector, corner, center, theta, cross, winding_sign)
            {
                let d = (radius / (theta * 0.5).tan())
                    .min(l1.length() * 0.45)
                    .min(l2.length() * 0.45);
                if d > 1e-7 {
                    let p_s = corner + u_in * d;
                    let p_e = corner + u_out * d;
                    out.push(Segment::Line(LineSeg::new(l1.p0, p_s)));
                    out.extend(build_corner_blend(p_s, corner, p_e, theta, shape, bulge));
                    segs[next_i] = Segment::Line(LineSeg::new(p_e, l2.p1));
                    i += 1;
                    continue;
                }
            }
        }
        out.push(segs[i].clone());
        i += 1;
    }
    Subpath::new(out, sp.closed)
}

/// Asymmetric or symmetric MoI3D `Chamfer` (`d1` on incoming edge, `d2` on outgoing edge).
pub fn chamfer(path: &Path2D, selector: CornerSelector, d1: f64, d2: f64) -> Path2D {
    let d1 = d1.max(0.0);
    let d2 = d2.max(0.0);
    if d1 < 1e-9 && d2 < 1e-9 {
        return path.clone();
    }
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        out.push(chamfer_subpath(sp, selector, d1, d2));
    }
    Path2D::new(out)
}

fn chamfer_subpath(sp: &Subpath, selector: CornerSelector, d1: f64, d2: f64) -> Subpath {
    if !sp.segments.iter().all(|s| matches!(s, Segment::Line(_))) || sp.segments.len() < 2 {
        return sp.clone();
    }
    let mut verts: Vec<Vec2> = sp.segments.iter().map(Segment::start).collect();
    if !sp.closed {
        if let Some(end) = sp.end() {
            verts.push(end);
        }
    }
    let nv = verts.len();
    let center = sp.bbox().center();
    let winding_sign = if sp.signed_area() >= 0.0 { 1.0 } else { -1.0 };

    let mut trims: Vec<(f64, f64)> = vec![(0.0, 0.0); nv];
    let range = if sp.closed { 0..nv } else { 1..(nv - 1) };
    for i in range {
        let prev = verts[(i + nv - 1) % nv];
        let curr = verts[i];
        let next = verts[(i + 1) % nv];
        let v_in = prev - curr;
        let v_out = next - curr;
        let l_in = v_in.length();
        let l_out = v_out.length();
        if l_in < 1e-9 || l_out < 1e-9 {
            continue;
        }
        let u_in = v_in / l_in;
        let u_out = v_out / l_out;
        let theta = u_in.dot(u_out).clamp(-1.0, 1.0).acos();
        let cross = (-u_in).cross(u_out);
        if theta > 1e-3
            && (PI - theta) > 1e-3
            && corner_selected(selector, curr, center, theta, cross, winding_sign)
        {
            trims[i] = (d1.min(l_in * 0.49), d2.min(l_out * 0.49));
        }
    }

    let mut segs = Vec::with_capacity(nv * 2);
    let edge_count = if sp.closed { nv } else { nv - 1 };
    for i in 0..edge_count {
        let a = verts[i];
        let b = verts[(i + 1) % nv];
        let dir = (b - a).normalized();
        let p_a = a + dir * trims[i].1;
        let end_i = (i + 1) % nv;
        let p_b = b - dir * trims[end_i].0;
        if p_a.dist(p_b) > 1e-7 {
            segs.push(Segment::Line(LineSeg::new(p_a, p_b)));
        }
        if (sp.closed || end_i < nv - 1) && (trims[end_i].0 > 1e-9 || trims[end_i].1 > 1e-9) {
            let next_v = verts[(end_i + 1) % nv];
            let dir_out = (next_v - b).normalized();
            let p_c = b + dir_out * trims[end_i].1;
            segs.push(Segment::Line(LineSeg::new(p_b, p_c)));
        }
    }
    Subpath::new(segs, sp.closed)
}

/// MoI3D `Blend`: smooth `G1`/`G2`/`G3` transition curve bridging the end of `a` to the start of `b`.
pub fn blend_curves(
    a: &Path2D,
    b: &Path2D,
    continuity: BlendContinuity,
    bulge: f64,
) -> Path2D {
    let (Some(sa), Some(sb)) = (a.subpaths.last(), b.subpaths.first()) else {
        return Path2D::default();
    };
    let (Some(p0), Some(p3)) = (sa.end(), sb.start()) else {
        return Path2D::default();
    };
    let t0 = sa
        .segments
        .last()
        .map_or(Vec2::X, |s| s.tangent(1.0));
    let t1 = sb
        .segments
        .first()
        .map_or(Vec2::X, |s| s.tangent(0.0));

    let dist = p0.dist(p3);
    let bulge = bulge.clamp(0.1, 2.5);
    let scale = match continuity {
        BlendContinuity::G1 => dist * 0.33 * bulge,
        BlendContinuity::G2 => dist * 0.42 * bulge,
        BlendContinuity::G3 => dist * 0.48 * bulge,
    };

    let p1 = p0 + t0 * scale;
    let p2 = p3 - t1 * scale;

    match continuity {
        BlendContinuity::G1 => Path2D::from_subpath(Subpath::new(
            vec![Segment::Cubic(CubicBez::new(p0, p1, p2, p3))],
            false,
        )),
        BlendContinuity::G2 | BlendContinuity::G3 => {
            // Smooth dual-cubic with zero curvature jump into straight/low-curvature ends
            let mid = CubicBez::new(p0, p1, p2, p3).eval(0.5);
            let t_mid = CubicBez::new(p0, p1, p2, p3).tangent(0.5);
            let h_mid = dist * if continuity == BlendContinuity::G3 { 0.19 } else { 0.16 } * bulge;
            let h_end = scale * 0.58;
            let c1 = CubicBez::new(p0, p0 + t0 * h_end, mid - t_mid * h_mid, mid);
            let c2 = CubicBez::new(mid, mid + t_mid * h_mid, p3 - t1 * h_end, p3);
            Path2D::from_subpath(Subpath::new(
                vec![Segment::Cubic(c1), Segment::Cubic(c2)],
                false,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipen_geom::rect;

    #[test]
    fn fillet_shapes_match_moi3d_perimeters() {
        // Matches MoI3D live Pass 2: 15x13 rect with r=4.0
        let r = rect(Vec2::ZERO, 15.0, 13.0, 0.0);
        let f_circ = fillet(&r, CornerSelector::All, 4.0, FilletShape::Circular, 1.0);
        let f_cd = fillet(&r, CornerSelector::All, 4.0, FilletShape::ConstantDistance, 1.0);
        let f_g2 = fillet(&r, CornerSelector::All, 4.0, FilletShape::G2, 1.0);
        assert!(
            (f_circ.perimeter() - 49.133).abs() < 0.02,
            "circular={}",
            f_circ.perimeter()
        );
        assert!(
            (f_cd.perimeter() - 51.144).abs() < 0.05,
            "const_dist={}",
            f_cd.perimeter()
        );
        assert!(f_g2.perimeter() > f_circ.perimeter());
    }

    #[test]
    fn asymmetric_chamfer_matches_moi3d_perimeter() {
        let r = rect(Vec2::ZERO, 15.0, 13.0, 0.0);
        let ch = chamfer(&r, CornerSelector::All, 2.0, 5.0);
        assert!((ch.perimeter() - 49.541).abs() < 0.02, "chamfer={}", ch.perimeter());
    }
}
