//! MoI3D-parity curve offsetting (`sharp`/`round`, `trim`, `bothsides`, `capends`),
//! inward `inset`, and Illustrator `expand_stroke` (Outline Stroke).

use std::f64::consts::PI;

use clipen_geom::{LineSeg, Path2D, RationalQuad, Subpath, Vec2};

use crate::boolean::{boolean_op, BooleanOp};

/// Corner join style for offsets and strokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JoinStyle {
    #[default]
    Round,
    Sharp,
    Bevel,
}

/// End-cap style for open strokes and capped double-sided offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CapStyle {
    #[default]
    Round,
    Butt,
    Square,
}

/// MoI3D-parity curve offset options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffsetOptions {
    pub join: JoinStyle,
    pub cap: CapStyle,
    pub miter_limit: f64,
    pub trim_self: bool,
    pub both_sides: bool,
    pub cap_ends: bool,
}

impl Default for OffsetOptions {
    fn default() -> Self {
        Self {
            join: JoinStyle::Round,
            cap: CapStyle::Round,
            miter_limit: 4.0,
            trim_self: true,
            both_sides: false,
            cap_ends: false,
        }
    }
}

/// Offset a 2D curve by signed distance `dist` (`+` left/outward, `-` right/inward).
/// Supports MoI3D's `both_sides` + `cap_ends` (turning any open curve into a closed ribbon).
pub fn offset_curve(path: &Path2D, dist: f64, opts: OffsetOptions) -> Path2D {
    if dist.abs() < 1e-9 {
        return path.clone();
    }
    let mut subpaths = Vec::new();
    for sp in &path.subpaths {
        if opts.both_sides {
            if !sp.closed && opts.cap_ends {
                subpaths.extend(stroke_open_subpath(sp, dist.abs(), opts.join, opts.cap, opts.miter_limit));
            } else {
                if let Some(a) = offset_single_subpath(sp, dist.abs(), opts) {
                    subpaths.push(a);
                }
                if let Some(b) = offset_single_subpath(sp, -dist.abs(), opts) {
                    subpaths.push(b);
                }
            }
        } else if let Some(s) = offset_single_subpath(sp, dist, opts) {
            subpaths.push(s);
        }
    }
    Path2D::new(subpaths)
}

/// Inward contour inset by positive distance `dist`.
pub fn inset(path: &Path2D, dist: f64, join: JoinStyle) -> Path2D {
    let mut subpaths = Vec::new();
    for sp in &path.subpaths {
        if !sp.closed {
            continue;
        }
        // Choose inward normal based on signed winding
        let sign = if sp.signed_area() >= 0.0 { 1.0 } else { -1.0 };
        let opts = OffsetOptions {
            join,
            trim_self: true,
            ..Default::default()
        };
        if let Some(inward) = offset_single_subpath(sp, sign * dist.abs(), opts) {
            // Reject collapsed / inverted loops
            if inward.signed_area().signum() == sp.signed_area().signum()
                && inward.signed_area().abs() > 1e-5
            {
                subpaths.push(inward);
            }
        }
    }
    Path2D::new(subpaths)
}

/// Convert any stroked open, closed, or dashed path into a watertight closed compound outline
/// (Illustrator `Object > Path > Outline Stroke`).
pub fn expand_stroke(
    path: &Path2D,
    width: f64,
    cap: CapStyle,
    join: JoinStyle,
    miter_limit: f64,
    dash: &[f64],
) -> Path2D {
    let half = (width * 0.5).max(1e-6);
    let source = if dash.is_empty() {
        path.clone()
    } else {
        apply_dash(path, dash)
    };

    let mut acc: Option<Path2D> = None;
    for sp in &source.subpaths {
        let pieces = if sp.closed {
            let opts = OffsetOptions {
                join,
                cap,
                miter_limit,
                trim_self: true,
                both_sides: false,
                cap_ends: false,
            };
            let sign = if sp.signed_area() >= 0.0 { -1.0 } else { 1.0 };
            let outer = offset_single_subpath(sp, sign * half, opts);
            let inner = offset_single_subpath(sp, -sign * half, opts);
            let mut sps = Vec::new();
            if let Some(o) = outer {
                sps.push(o);
            }
            if let Some(i) = inner {
                if i.signed_area().abs() > 1e-5 {
                    sps.push(i.reverse());
                }
            }
            sps
        } else {
            stroke_open_subpath(sp, half, join, cap, miter_limit)
        };
        let piece_path = Path2D::new(pieces);
        acc = Some(match acc {
            None => piece_path,
            Some(prev) => boolean_op(&prev, &piece_path, BooleanOp::Union),
        });
    }
    acc.unwrap_or_default()
}

fn offset_single_subpath(sp: &Subpath, dist: f64, opts: OffsetOptions) -> Option<Subpath> {
    let pts = sp.flatten(0.05);
    if pts.len() < 2 {
        return None;
    }
    let out_pts = offset_polyline(&pts, sp.closed, dist, opts.join, opts.miter_limit);
    if out_pts.len() < 2 {
        return None;
    }
    let cleaned = if opts.trim_self && sp.closed {
        prune_self_intersections(&out_pts)
    } else {
        out_pts
    };
    if cleaned.len() < 2 {
        return None;
    }
    Some(Subpath::from_polyline(&cleaned, sp.closed))
}

fn stroke_open_subpath(
    sp: &Subpath,
    half: f64,
    join: JoinStyle,
    cap: CapStyle,
    miter_limit: f64,
) -> Vec<Subpath> {
    let pts = sp.flatten(0.05);
    if pts.len() < 2 {
        return Vec::new();
    }
    let left = offset_polyline(&pts, false, half, join, miter_limit);
    let mut right = offset_polyline(&pts, false, -half, join, miter_limit);
    right.reverse();

    let mut ring = Vec::with_capacity(left.len() + right.len() + 16);
    ring.extend_from_slice(&left);

    // End cap connecting left.last() -> right.first()
    if let (Some(&l_end), Some(&r_end)) = (left.last(), right.first()) {
        let end_pt = pts[pts.len() - 1];
        let dir = (end_pt - pts[pts.len() - 2]).normalized();
        append_cap(&mut ring, end_pt, l_end, r_end, dir, half, cap);
    }

    ring.extend_from_slice(&right);

    // Start cap connecting right.last() -> left.first()
    if let (Some(&r_start), Some(&l_start)) = (right.last(), left.first()) {
        let start_pt = pts[0];
        let dir = (pts[0] - pts[1]).normalized();
        append_cap(&mut ring, start_pt, r_start, l_start, dir, half, cap);
    }

    vec![Subpath::from_polyline(&ring, true)]
}

fn append_cap(
    ring: &mut Vec<Vec2>,
    center: Vec2,
    from: Vec2,
    to: Vec2,
    outward_dir: Vec2,
    half: f64,
    cap: CapStyle,
) {
    match cap {
        CapStyle::Butt => {}
        CapStyle::Square => {
            ring.push(from + outward_dir * half);
            ring.push(to + outward_dir * half);
        }
        CapStyle::Round => {
            let a0 = (from - center).angle();
            let a1 = (to - center).angle();
            let mut sweep = (a1 - a0).rem_euclid(std::f64::consts::TAU);
            if sweep > PI + 1e-4 {
                sweep -= std::f64::consts::TAU;
            }
            // Ensure arc bulges outward along outward_dir
            let mid_dir = Vec2::from_angle(a0 + sweep * 0.5);
            if mid_dir.dot(outward_dir) < 0.0 {
                sweep = if sweep >= 0.0 {
                    sweep - std::f64::consts::TAU
                } else {
                    sweep + std::f64::consts::TAU
                };
            }
            let steps = 8usize;
            for i in 1..steps {
                let a = a0 + sweep * (i as f64 / steps as f64);
                ring.push(center + Vec2::from_angle(a) * half);
            }
        }
    }
}

fn offset_polyline(
    pts: &[Vec2],
    closed: bool,
    dist: f64,
    join: JoinStyle,
    miter_limit: f64,
) -> Vec<Vec2> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let seg_count = if closed { n } else { n - 1 };
    let mut segs: Vec<(Vec2, Vec2, Vec2)> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let d = b - a;
        let len = d.length();
        if len < 1e-10 {
            continue;
        }
        let normal = (d / len).perp();
        segs.push((a + normal * dist, b + normal * dist, normal));
    }
    if segs.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(segs.len() * 2);
    if !closed {
        out.push(segs[0].0);
    }

    let m = segs.len();
    let join_count = if closed { m } else { m - 1 };
    for i in 0..join_count {
        let (a0, a1, n0) = segs[i];
        let (b0, b1, n1) = segs[(i + 1) % m];
        let corner_origin = a1 - n0 * dist;

        let cross = n0.cross(n1);
        let is_outer = cross * dist < -1e-9;

        if !is_outer {
            // Inner corner or nearly collinear: intersect offset lines
            if let Some(ip) = line_line_intersect(a0, a1, b0, b1) {
                if ip.dist(corner_origin) <= dist.abs() * miter_limit * 2.0 {
                    out.push(ip);
                    continue;
                }
            }
            out.push(a1);
            out.push(b0);
            continue;
        }

        match join {
            JoinStyle::Bevel => {
                out.push(a1);
                out.push(b0);
            }
            JoinStyle::Sharp => {
                if let Some(ip) = line_line_intersect(a0, a1, b0, b1) {
                    if ip.dist(corner_origin) <= dist.abs() * miter_limit {
                        out.push(ip);
                        continue;
                    }
                }
                out.push(a1);
                out.push(b0);
            }
            JoinStyle::Round => {
                out.push(a1);
                let a_start = (a1 - corner_origin).angle();
                let a_end = (b0 - corner_origin).angle();
                let mut sweep = (a_end - a_start).rem_euclid(std::f64::consts::TAU);
                if dist > 0.0 && sweep > PI {
                    sweep -= std::f64::consts::TAU;
                } else if dist < 0.0 && sweep < PI {
                    // keep short arc
                }
                if sweep.abs() > PI {
                    sweep = if sweep > 0.0 {
                        sweep - std::f64::consts::TAU
                    } else {
                        sweep + std::f64::consts::TAU
                    };
                }
                let steps = ((sweep.abs() / (PI / 8.0)).ceil() as usize).clamp(2, 12);
                for s in 1..steps {
                    let ang = a_start + sweep * (s as f64 / steps as f64);
                    out.push(corner_origin + Vec2::from_angle(ang) * dist.abs());
                }
                out.push(b0);
            }
        }
    }

    if !closed {
        out.push(segs[m - 1].1);
    }
    out
}

fn line_line_intersect(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> Option<Vec2> {
    let da = a1 - a0;
    let db = b1 - b0;
    let denom = da.cross(db);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = (b0 - a0).cross(db) / denom;
    Some(a0 + da * t)
}

/// Remove simple local self-intersection bow-tie loops produced by inward offsets.
fn prune_self_intersections(pts: &[Vec2]) -> Vec<Vec2> {
    let mut ring = pts.to_vec();
    let mut changed = true;
    let mut guard = 0;
    while changed && ring.len() >= 4 && guard < 32 {
        changed = false;
        guard += 1;
        let n = ring.len();
        'outer: for i in 0..n {
            let a0 = ring[i];
            let a1 = ring[(i + 1) % n];
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let b0 = ring[j];
                let b1 = ring[(j + 1) % n];
                if let Some(ip) = seg_seg_proper_intersect(a0, a1, b0, b1) {
                    // Keep the larger-area sub-loop
                    let mut loop1 = vec![ip];
                    loop1.extend_from_slice(&ring[(i + 1)..=j]);
                    let mut loop2 = vec![ip];
                    loop2.extend_from_slice(&ring[(j + 1)..n]);
                    loop2.extend_from_slice(&ring[0..=i]);
                    ring = if poly_area(&loop1).abs() >= poly_area(&loop2).abs() {
                        loop1
                    } else {
                        loop2
                    };
                    changed = true;
                    break 'outer;
                }
            }
        }
    }
    ring
}

fn seg_seg_proper_intersect(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> Option<Vec2> {
    let da = a1 - a0;
    let db = b1 - b0;
    let denom = da.cross(db);
    if denom.abs() < 1e-12 {
        return None;
    }
    let ab = b0 - a0;
    let t = ab.cross(db) / denom;
    let u = ab.cross(da) / denom;
    if t > 1e-6 && t < 1.0 - 1e-6 && u > 1e-6 && u < 1.0 - 1e-6 {
        Some(a0 + da * t)
    } else {
        None
    }
}

fn poly_area(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        sum += pts[i].cross(pts[(i + 1) % n]);
    }
    0.5 * sum
}

fn apply_dash(path: &Path2D, dash: &[f64]) -> Path2D {
    let pattern: Vec<f64> = dash.iter().copied().filter(|&v| v > 1e-6).collect();
    if pattern.is_empty() {
        return path.clone();
    }
    let mut out = Vec::new();
    for sp in &path.subpaths {
        let mut pts = sp.flatten(0.1);
        if sp.closed && pts.len() >= 2 {
            pts.push(pts[0]);
        }
        if pts.len() < 2 {
            continue;
        }
        let mut pat_idx = 0usize;
        let mut drawing = true;
        let mut rem = pattern[0];
        let mut current: Vec<Vec2> = vec![pts[0]];

        for w in pts.windows(2) {
            let mut a = w[0];
            let b = w[1];
            let mut seg_rem = a.dist(b);
            let dir = if seg_rem > 1e-12 {
                (b - a) / seg_rem
            } else {
                continue;
            };
            while seg_rem > 1e-9 {
                if seg_rem >= rem {
                    let next = a + dir * rem;
                    if drawing {
                        current.push(next);
                        if current.len() >= 2 {
                            out.push(Subpath::from_polyline(&current, false));
                        }
                        current.clear();
                    } else {
                        current.push(next);
                    }
                    a = next;
                    seg_rem -= rem;
                    pat_idx = (pat_idx + 1) % pattern.len();
                    drawing = !drawing;
                    rem = pattern[pat_idx];
                } else {
                    if drawing {
                        current.push(b);
                    }
                    rem -= seg_rem;
                    seg_rem = 0.0;
                }
            }
        }
        if drawing && current.len() >= 2 {
            out.push(Subpath::from_polyline(&current, false));
        }
    }
    Path2D::new(out)
}

#[allow(dead_code)]
fn _keep_imports_used() -> (LineSeg, RationalQuad) {
    (
        LineSeg::new(Vec2::ZERO, Vec2::X),
        RationalQuad::new(Vec2::ZERO, Vec2::X, Vec2::Y, 1.0),
    )
}
