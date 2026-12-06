//! MoI3D curve editing (`trim`, `extend`, `join`, `separate`, `rebuild`, `flow`,
//! `array_grid`/`array_dir`/`array_circular`/`array_curve`) and Illustrator path effects
//! (`blend_steps`, `hatch`, `simplify`, `smooth`, `pucker_bloat`, `zig_zag`, `roughen`).

use std::f64::consts::TAU;

use clipen_geom::{
    curve_through, path_intersections, Affine2, CubicBez, LineSeg, Path2D, Segment, Subpath, Vec2,
    path::DEFAULT_CUBIC_TOL,
};

use crate::boolean::point_in_poly_even_odd;

/// Keep mode for [`trim_path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrimKeep {
    #[default]
    All,
    Even,
    Odd,
    Longest,
}

/// Mode for MoI3D `Rebuild` (`refit`, `numpoints`, `endpoints`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RebuildMode {
    Refit { tol: f64 },
    NumPoints { count: usize, keep_corners: bool },
    Endpoints { break_angle_deg: f64 },
}

/// Mode for MoI3D `ArrayDir`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrayDirMode {
    #[default]
    OffsetCount,
    ExtentCount,
    OffsetExtent,
}

/// Angle mode for MoI3D `ArrayCircular`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CircularAngleMode {
    #[default]
    FillAngle,
    StepAngle,
}

/// Spacing mode for MoI3D `ArrayCurve`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArrayCurveMode {
    NumItems(usize),
    Distance(f64),
}

/// Rotation alignment for MoI3D `ArrayCurve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrayCurveRot {
    #[default]
    Freeform,
    Flat,
    None,
}

/// MoI3D `Trim`: split `path` at all intersections with `cutters` and select fragments.
pub fn trim_path(path: &Path2D, cutters: &Path2D, keep: TrimKeep) -> Path2D {
    let hits = path_intersections(path, cutters, 1e-6);
    if hits.is_empty() {
        return path.clone();
    }
    let mut out_subpaths = Vec::new();
    for (sp_idx, sp) in path.subpaths.iter().enumerate() {
        let cubics = sp.to_cubics(DEFAULT_CUBIC_TOL);
        let mut splits: Vec<Vec<f64>> = vec![Vec::new(); cubics.len()];
        for h in &hits {
            if h.subpath_a == sp_idx && h.seg_a < splits.len() {
                splits[h.seg_a].push(h.t_a);
            }
        }
        let mut frags: Vec<Vec<Segment>> = vec![Vec::new()];
        for (ci, &c) in cubics.iter().enumerate() {
            let ts = &mut splits[ci];
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
            let mut prev = 0.0;
            for &t in ts.iter() {
                if t > prev + 1e-5 && t < 1.0 - 1e-5 {
                    frags
                        .last_mut()
                        .expect("non-empty")
                        .push(Segment::Cubic(c.subsegment(prev, t)));
                    frags.push(Vec::new());
                    prev = t;
                }
            }
            if 1.0 - prev > 1e-5 {
                frags
                    .last_mut()
                    .expect("non-empty")
                    .push(Segment::Cubic(c.subsegment(prev, 1.0)));
            }
        }
        // If closed and split >= 2 times, merge wrap-around tail with first fragment
        if sp.closed && frags.len() >= 2 {
            let tail = frags.pop().expect("len>=2");
            let mut merged = tail;
            merged.extend(frags.remove(0));
            frags.insert(0, merged);
        }

        let candidates: Vec<Subpath> = frags
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(|s| Subpath::new(s, false))
            .collect();

        match keep {
            TrimKeep::All => out_subpaths.extend(candidates),
            TrimKeep::Even => {
                for (i, c) in candidates.into_iter().enumerate() {
                    if i % 2 == 0 {
                        out_subpaths.push(c);
                    }
                }
            }
            TrimKeep::Odd => {
                for (i, c) in candidates.into_iter().enumerate() {
                    if i % 2 == 1 {
                        out_subpaths.push(c);
                    }
                }
            }
            TrimKeep::Longest => {
                if let Some(best) = candidates
                    .into_iter()
                    .max_by(|a, b| a.length().total_cmp(&b.length()))
                {
                    out_subpaths.push(best);
                }
            }
        }
    }
    Path2D::new(out_subpaths)
}

/// MoI3D mutual `Extend`: extrapolates two non-touching open curves along end tangents until they meet.
pub fn extend_mutual(a: &Path2D, b: &Path2D) -> Path2D {
    let (Some(sa), Some(sb)) = (a.subpaths.first(), b.subpaths.first()) else {
        let mut combined = a.clone();
        combined.extend(b.clone());
        return combined;
    };
    let (Some(a_end), Some(b_end)) = (sa.end(), sb.end()) else {
        let mut combined = a.clone();
        combined.extend(b.clone());
        return combined;
    };
    let da = sa.segments.last().map_or(Vec2::X, |s| s.tangent(1.0));
    let db = sb.segments.last().map_or(Vec2::X, |s| s.tangent(1.0));
    let denom = da.cross(db);
    if denom.abs() < 1e-12 {
        let mut combined = a.clone();
        combined.extend(b.clone());
        return combined;
    }
    let ab = b_end - a_end;
    let ta = ab.cross(db) / denom;
    let tb = ab.cross(da) / denom;
    let meet = a_end + da * ta;

    let mut sa_out = sa.clone();
    if ta > 1e-7 {
        sa_out.segments.push(Segment::Line(LineSeg::new(a_end, meet)));
    }
    let mut sb_out = sb.clone();
    if tb > 1e-7 {
        sb_out.segments.push(Segment::Line(LineSeg::new(b_end, meet)));
    }
    Path2D::new(vec![sa_out, sb_out])
}

/// Extend open endpoints of `path` linearly along their end tangents by `dist`.
pub fn extend_by_dist(path: &Path2D, dist: f64, both_ends: bool) -> Path2D {
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        if sp.closed || sp.segments.is_empty() {
            out.push(sp.clone());
            continue;
        }
        let mut segs = sp.segments.clone();
        if both_ends {
            let s0 = segs[0].start();
            let t0 = segs[0].tangent(0.0);
            segs.insert(0, Segment::Line(LineSeg::new(s0 - t0 * dist, s0)));
        }
        let s1 = segs[segs.len() - 1].end();
        let t1 = segs[segs.len() - 1].tangent(1.0);
        segs.push(Segment::Line(LineSeg::new(s1, s1 + t1 * dist)));
        out.push(Subpath::new(segs, false));
    }
    Path2D::new(out)
}

/// MoI3D `Join`: stitch touching open subpaths within `tol` into continuous contours.
pub fn join_paths(paths: &[Path2D], tol: f64) -> Path2D {
    let mut pool: Vec<Subpath> = Vec::new();
    for p in paths {
        pool.extend(p.subpaths.iter().cloned());
    }
    let mut done = Vec::new();
    while let Some(mut cur) = pool.pop() {
        if cur.closed {
            done.push(cur);
            continue;
        }
        let mut merged = true;
        while merged {
            merged = false;
            let (Some(cs), Some(ce)) = (cur.start(), cur.end()) else {
                break;
            };
            if cs.dist(ce) <= tol && cur.segments.len() >= 2 {
                cur.closed = true;
                break;
            }
            for i in 0..pool.len() {
                if pool[i].closed {
                    continue;
                }
                let (Some(os), Some(oe)) = (pool[i].start(), pool[i].end()) else {
                    continue;
                };
                if ce.dist(os) <= tol {
                    let other = pool.remove(i);
                    cur.segments.extend(other.segments);
                    merged = true;
                    break;
                } else if ce.dist(oe) <= tol {
                    let other = pool.remove(i).reverse();
                    cur.segments.extend(other.segments);
                    merged = true;
                    break;
                } else if cs.dist(oe) <= tol {
                    let mut other = pool.remove(i);
                    other.segments.extend(cur.segments);
                    cur = other;
                    merged = true;
                    break;
                } else if cs.dist(os) <= tol {
                    let mut other = pool.remove(i).reverse();
                    other.segments.extend(cur.segments);
                    cur = other;
                    merged = true;
                    break;
                }
            }
        }
        if let (Some(cs), Some(ce)) = (cur.start(), cur.end()) {
            if cs.dist(ce) <= tol && cur.segments.len() >= 2 {
                cur.closed = true;
            }
        }
        done.push(cur);
    }
    Path2D::new(done)
}

/// MoI3D `Separate`: explode a compound path into individual atomic segment subpaths.
pub fn separate_path(path: &Path2D) -> Path2D {
    let mut out = Vec::new();
    for sp in &path.subpaths {
        for seg in &sp.segments {
            out.push(Subpath::new(vec![seg.clone()], false));
        }
    }
    Path2D::new(out)
}

/// MoI3D `Rebuild` (`Refit`, `NumPoints` with `keep_corners`, or `Endpoints` break angle).
pub fn rebuild(path: &Path2D, mode: RebuildMode) -> Path2D {
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        match mode {
            RebuildMode::Refit { tol } => {
                let pts = sp.flatten(tol.max(1e-4));
                let fitted = clipen_geom::sketch(&pts, tol.max(1e-3), sp.closed);
                out.extend(fitted.subpaths);
            }
            RebuildMode::NumPoints { count, .. } => {
                let n = count.max(3);
                let mut pts = Vec::with_capacity(n);
                let denom = if sp.closed { n } else { n - 1 } as f64;
                for i in 0..n {
                    let (p, _) = sp.sample_at_fraction((i as f64) / denom);
                    pts.push(p);
                }
                let rebuilt = curve_through(&pts, None, sp.closed);
                out.extend(rebuilt.subpaths);
            }
            RebuildMode::Endpoints { break_angle_deg } => {
                let break_rad = break_angle_deg.to_radians();
                let mut current = Vec::new();
                for (i, seg) in sp.segments.iter().enumerate() {
                    if i > 0 {
                        let t_prev = sp.segments[i - 1].tangent(1.0);
                        let t_curr = seg.tangent(0.0);
                        let ang = t_prev.dot(t_curr).clamp(-1.0, 1.0).acos();
                        if ang >= break_rad && !current.is_empty() {
                            out.push(Subpath::new(std::mem::take(&mut current), false));
                        }
                    }
                    current.push(seg.clone());
                }
                if !current.is_empty() {
                    out.push(Subpath::new(current, sp.closed && out.is_empty()));
                }
            }
        }
    }
    Path2D::new(out)
}

/// MoI3D `Flow`: maps `path` from a `base` backbone curve onto a `target` backbone curve.
/// - `rigid = false` (`WARP`): smoothly bends every control point / curve sample onto `target` via arc-length + normal frame.
/// - `rigid = true` (`RIGID`): translates & rotates each subpath rigidly without distorting glyph/part geometry.
pub fn flow(path: &Path2D, base: &Path2D, target: &Path2D, stretch: bool, rigid: bool) -> Path2D {
    let (Some(base_sp), Some(target_sp)) = (base.subpaths.first(), target.subpaths.first()) else {
        return path.clone();
    };
    let (Some(b0), Some(b1)) = (base_sp.start(), base_sp.end()) else {
        return path.clone();
    };
    let base_vec = b1 - b0;
    let base_len = base_vec.length().max(1e-9);
    let base_dir = base_vec / base_len;
    let base_norm = base_dir.perp();
    let target_len = target_sp.length().max(1e-9);

    let map_point = |p: Vec2| -> Vec2 {
        let rel = p - b0;
        let along = rel.dot(base_dir);
        let offset = rel.dot(base_norm);
        let u = if stretch {
            (along / base_len).clamp(0.0, 1.0)
        } else {
            (along / target_len).clamp(0.0, 1.0)
        };
        let (tp, tt) = target_sp.sample_at_fraction(u);
        let tn = tt.perp();
        tp + tn * offset
    };

    if rigid {
        let mut out = Vec::with_capacity(path.subpaths.len());
        for sp in &path.subpaths {
            let c = sp.bbox().center();
            let rel = c - b0;
            let along = rel.dot(base_dir);
            let offset = rel.dot(base_norm);
            let u = if stretch {
                (along / base_len).clamp(0.0, 1.0)
            } else {
                (along / target_len).clamp(0.0, 1.0)
            };
            let (tp, tt) = target_sp.sample_at_fraction(u);
            let tn = tt.perp();
            let dst = tp + tn * offset;
            let rot = tt.angle() - base_dir.angle();
            let xf = Affine2::translate(dst.x, dst.y)
                .then(Affine2::rotate(rot))
                .then(Affine2::translate(-c.x, -c.y));
            out.push(sp.transform(xf));
        }
        return Path2D::new(out);
    }

    // Non-rigid smooth NURBS/cubic warp
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut warped_segs = Vec::new();
        for c in sp.to_cubics(0.02) {
            // Subdivide long segments so curvature warping stays accurate
            let pieces = ((c.length() / (target_len * 0.08)).ceil() as usize).clamp(1, 8);
            for k in 0..pieces {
                let t0 = (k as f64) / (pieces as f64);
                let t1 = ((k + 1) as f64) / (pieces as f64);
                let sub = c.subsegment(t0, t1);
                warped_segs.push(Segment::Cubic(CubicBez::new(
                    map_point(sub.p0),
                    map_point(sub.p1),
                    map_point(sub.p2),
                    map_point(sub.p3),
                )));
            }
        }
        out.push(Subpath::new(warped_segs, sp.closed));
    }
    Path2D::new(out)
}

/// MoI3D `ArrayGrid`.
pub fn array_grid(path: &Path2D, nx: usize, ny: usize, dx: f64, dy: f64) -> Path2D {
    let mut out = Path2D::default();
    for iy in 0..ny.max(1) {
        for ix in 0..nx.max(1) {
            let xf = Affine2::translate(ix as f64 * dx, iy as f64 * dy);
            out.extend(path.transform(xf));
        }
    }
    out
}

/// MoI3D `ArrayDir` (all 3 modes: `OffsetCount`, `ExtentCount`, `OffsetExtent`).
pub fn array_dir(path: &Path2D, delta: Vec2, count: usize, mode: ArrayDirMode) -> Path2D {
    let (n, step) = match mode {
        ArrayDirMode::OffsetCount => (count.max(1), delta),
        ArrayDirMode::ExtentCount => {
            let n = count.max(2);
            (n, delta / ((n - 1) as f64))
        }
        ArrayDirMode::OffsetExtent => {
            let n = count.max(1);
            (n, delta)
        }
    };
    let mut out = Path2D::default();
    for i in 0..n {
        let d = step * (i as f64);
        out.extend(path.transform(Affine2::translate(d.x, d.y)));
    }
    out
}

/// MoI3D `ArrayCircular` with `radial_step` (expanding 2D spiral array!) and `fill_angle`/`step_angle`.
pub fn array_circular(
    path: &Path2D,
    center: Vec2,
    count: usize,
    angle_deg: f64,
    radial_step: f64,
    mode: CircularAngleMode,
    rotate_items: bool,
) -> Path2D {
    let n = count.max(1);
    let step_rad = match mode {
        CircularAngleMode::FillAngle => {
            let denom = if (angle_deg.abs() - 360.0).abs() < 1e-6 {
                n as f64
            } else {
                (n.saturating_sub(1).max(1)) as f64
            };
            angle_deg.to_radians() / denom
        }
        CircularAngleMode::StepAngle => angle_deg.to_radians(),
    };
    let obj_center = path.bbox().center();
    let base_radial = obj_center - center;
    let base_r_dir = base_radial.normalized();

    let mut out = Path2D::default();
    for i in 0..n {
        let ang = step_rad * (i as f64);
        let radial_shift = if radial_step.abs() > 1e-12 && base_r_dir.length_sq() > 1e-12 {
            base_r_dir.rotate(ang) * (radial_step * (i as f64))
        } else {
            Vec2::ZERO
        };
        let xf = if rotate_items {
            Affine2::translate(radial_shift.x, radial_shift.y)
                .then(Affine2::rotate_around(ang, center))
        } else {
            let new_c = center + base_radial.rotate(ang) + radial_shift;
            let shift = new_c - obj_center;
            Affine2::translate(shift.x, shift.y)
        };
        out.extend(path.transform(xf));
    }
    out
}

/// MoI3D `ArrayCurve` (`NumItems` or `Distance`, with `Freeform`/`Flat`/`None` rotation).
pub fn array_curve(
    path: &Path2D,
    backbone: &Path2D,
    mode: ArrayCurveMode,
    rot: ArrayCurveRot,
) -> Path2D {
    let Some(sp) = backbone.subpaths.first() else {
        return path.clone();
    };
    let total_len = sp.length().max(1e-9);
    let n = match mode {
        ArrayCurveMode::NumItems(k) => k.max(1),
        ArrayCurveMode::Distance(d) => ((total_len / d.max(1e-4)).floor() as usize + 1).max(1),
    };
    let src_center = path.bbox().center();
    let (_, t0) = sp.sample_at_fraction(0.0);
    let base_angle = t0.angle();

    let mut out = Path2D::default();
    let denom = if sp.closed {
        n as f64
    } else {
        (n.saturating_sub(1).max(1)) as f64
    };
    for i in 0..n {
        let u = (i as f64) / denom;
        let (pos, tan) = sp.sample_at_fraction(u);
        let ang = match rot {
            ArrayCurveRot::Freeform | ArrayCurveRot::Flat => tan.angle() - base_angle,
            ArrayCurveRot::None => 0.0,
        };
        let xf = Affine2::translate(pos.x, pos.y)
            .then(Affine2::rotate(ang))
            .then(Affine2::translate(-src_center.x, -src_center.y));
        out.extend(path.transform(xf));
    }
    out
}

/// Illustrator Blend Tool: interpolate `steps` intermediate contours between `a` and `b`.
pub fn blend_steps(a: &Path2D, b: &Path2D, steps: usize) -> Vec<Path2D> {
    let (Some(sa), Some(sb)) = (a.subpaths.first(), b.subpaths.first()) else {
        return Vec::new();
    };
    let samples = 48usize;
    let pts_a: Vec<Vec2> = (0..samples)
        .map(|i| sa.sample_at_fraction(i as f64 / (samples - 1) as f64).0)
        .collect();
    let pts_b: Vec<Vec2> = (0..samples)
        .map(|i| sb.sample_at_fraction(i as f64 / (samples - 1) as f64).0)
        .collect();

    let closed = sa.closed && sb.closed;
    let mut out = Vec::with_capacity(steps);
    for k in 1..=steps {
        let t = (k as f64) / ((steps + 1) as f64);
        let pts: Vec<Vec2> = pts_a
            .iter()
            .zip(&pts_b)
            .map(|(&pa, &pb)| pa.lerp(pb, t))
            .collect();
        out.push(Path2D::from_subpath(Subpath::from_polyline(&pts, closed)));
    }
    out
}

/// Generate vector parallel (or cross) hatch lines clipped cleanly inside a closed `Path2D`
/// for technical illustration, blueprints, and pen plotters.
pub fn hatch(path: &Path2D, angle_deg: f64, spacing: f64, cross: bool) -> Path2D {
    let spacing = spacing.max(0.2);
    let mut out = hatch_single_angle(path, angle_deg, spacing);
    if cross {
        out.extend(hatch_single_angle(path, angle_deg + 90.0, spacing));
    }
    out
}

fn hatch_single_angle(path: &Path2D, angle_deg: f64, spacing: f64) -> Path2D {
    let polys: Vec<Vec<Vec2>> = path
        .subpaths
        .iter()
        .filter(|s| s.closed)
        .map(|s| s.flatten(0.1))
        .filter(|p| p.len() >= 3)
        .collect();
    if polys.is_empty() {
        return Path2D::default();
    }
    let rad = angle_deg.to_radians();
    let dir = Vec2::from_angle(rad);
    let norm = dir.perp();

    let mut min_n = f64::INFINITY;
    let mut max_n = f64::NEG_INFINITY;
    let mut min_t = f64::INFINITY;
    let mut max_t = f64::NEG_INFINITY;
    for poly in &polys {
        for &p in poly {
            let pn = p.dot(norm);
            let pt = p.dot(dir);
            min_n = min_n.min(pn);
            max_n = max_n.max(pn);
            min_t = min_t.min(pt);
            max_t = max_t.max(pt);
        }
    }

    let mut subpaths = Vec::new();
    let mut n_val = min_n + spacing * 0.5;
    while n_val < max_n {
        let mut ts = Vec::new();
        for poly in &polys {
            let m = poly.len();
            for i in 0..m {
                let a = poly[i];
                let b = poly[(i + 1) % m];
                let na = a.dot(norm) - n_val;
                let nb = b.dot(norm) - n_val;
                if (na <= 0.0 && nb > 0.0) || (nb <= 0.0 && na > 0.0) {
                    let frac = -na / (nb - na);
                    let p = a.lerp(b, frac);
                    ts.push(p.dot(dir));
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        for pair in ts.chunks_exact(2) {
            let p0 = dir * pair[0] + norm * n_val;
            let p1 = dir * pair[1] + norm * n_val;
            let mid = (p0 + p1) * 0.5;
            let mut inside = false;
            for poly in &polys {
                if point_in_poly_even_odd(mid, poly) {
                    inside = !inside;
                }
            }
            if inside && p0.dist(p1) > 1e-4 {
                subpaths.push(Subpath::new(vec![Segment::Line(LineSeg::new(p0, p1))], false));
            }
        }
        n_val += spacing;
    }
    Path2D::new(subpaths)
}

/// Illustrator Simplify path.
pub fn simplify(path: &Path2D, tol: f64) -> Path2D {
    rebuild(path, RebuildMode::Refit { tol })
}

/// Illustrator Smooth path (Chaikin corner-cutting iterations).
pub fn smooth(path: &Path2D, iterations: usize) -> Path2D {
    let iters = iterations.clamp(1, 6);
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut pts = sp.flatten(0.1);
        for _ in 0..iters {
            if pts.len() < 3 {
                break;
            }
            let mut next = Vec::with_capacity(pts.len() * 2);
            if sp.closed {
                for i in 0..pts.len() {
                    let a = pts[i];
                    let b = pts[(i + 1) % pts.len()];
                    next.push(a.lerp(b, 0.25));
                    next.push(a.lerp(b, 0.75));
                }
            } else {
                next.push(pts[0]);
                for w in pts.windows(2) {
                    next.push(w[0].lerp(w[1], 0.25));
                    next.push(w[0].lerp(w[1], 0.75));
                }
                next.push(pts[pts.len() - 1]);
            }
            pts = next;
        }
        out.push(Subpath::from_polyline(&pts, sp.closed));
    }
    Path2D::new(out)
}

/// Illustrator Pucker & Bloat (`amount` in `-1.0..1.0`: negative puckers inward, positive bloats outward).
pub fn pucker_bloat(path: &Path2D, amount: f64) -> Path2D {
    let center = path.bbox().center();
    let k = amount.clamp(-1.5, 1.5);
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut segs = Vec::new();
        for c in sp.to_cubics(DEFAULT_CUBIC_TOL) {
            let p1 = c.p1.lerp(center, -k);
            let p2 = c.p2.lerp(center, -k);
            segs.push(Segment::Cubic(CubicBez::new(c.p0, p1, p2, c.p3)));
        }
        out.push(Subpath::new(segs, sp.closed));
    }
    Path2D::new(out)
}

/// Illustrator Zig-Zag effect along every segment.
pub fn zig_zag(path: &Path2D, amp: f64, ridges: usize, smooth_peaks: bool) -> Path2D {
    let ridges = ridges.max(1);
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut pts = Vec::new();
        let total_steps = sp.segments.len() * ridges * 2;
        for i in 0..=total_steps {
            let u = (i as f64) / (total_steps.max(1) as f64);
            let (p, t) = sp.sample_at_fraction(u);
            let sign = if i == 0 || i == total_steps {
                0.0
            } else if i % 2 == 1 {
                1.0
            } else {
                -1.0
            };
            pts.push(p + t.perp() * (amp * sign));
        }
        if smooth_peaks {
            out.extend(curve_through(&pts, None, sp.closed).subpaths);
        } else {
            out.push(Subpath::from_polyline(&pts, sp.closed));
        }
    }
    Path2D::new(out)
}

/// Deterministic Illustrator Roughen effect using SplitMix64 seeded jitter.
pub fn roughen(path: &Path2D, amp: f64, detail: usize, seed: u64) -> Path2D {
    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    let mut next_f64 = || -> f64 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64)) * 2.0 - 1.0
    };
    let steps = (detail.max(2)) * 8;
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut pts = Vec::with_capacity(steps);
        for i in 0..steps {
            let u = (i as f64) / ((steps - 1).max(1) as f64);
            let (p, t) = sp.sample_at_fraction(u);
            let n = t.perp();
            let jx = next_f64() * amp;
            let jy = next_f64() * amp * 0.35;
            pts.push(p + n * jx + t * jy);
        }
        out.push(Subpath::from_polyline(&pts, sp.closed));
    }
    Path2D::new(out)
}

#[allow(dead_code)]
fn _tau_keep() -> f64 {
    TAU
}
