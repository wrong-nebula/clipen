//! Illustrator Vector Brush Engines, Variable-Width Strokes, Arrowheads, Corner-Aligned Dashes,
//! Scribble Fill, Transform Each, Tweak, and Repeat/Symmetry Tiles.

use std::f64::consts::{PI, TAU};

use clipen_geom::{
    curve_through, path::DEFAULT_CUBIC_TOL, Affine2, CubicBez, LineSeg, Path2D, Segment, Subpath,
    Vec2,
};

use crate::boolean::{boolean_op, point_in_poly_even_odd, BooleanOp};
use crate::offset::{CapStyle, JoinStyle};

/// A single width profile control point `(t, left_width, right_width)` along a path (`t` in `0..=1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidthStop {
    pub t: f64,
    pub left: f64,
    pub right: f64,
}

/// Illustrator Width Tool: expand a path into a closed outline using an asymmetric variable-width profile.
pub fn variable_width_stroke(path: &Path2D, stops: &[WidthStop]) -> Path2D {
    if stops.is_empty() {
        return path.clone();
    }
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));

    let sample_w = |u: f64| -> (f64, f64) {
        if u <= sorted[0].t {
            return (sorted[0].left, sorted[0].right);
        }
        for w in sorted.windows(2) {
            if u <= w[1].t {
                let span = (w[1].t - w[0].t).max(1e-9);
                let frac = (u - w[0].t) / span;
                // Smoothstep interpolation like Illustrator's variable width profiles
                let s = frac * frac * (3.0 - 2.0 * frac);
                return (
                    w[0].left + (w[1].left - w[0].left) * s,
                    w[0].right + (w[1].right - w[0].right) * s,
                );
            }
        }
        let last = sorted[sorted.len() - 1];
        (last.left, last.right)
    };

    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let steps = ((sp.length() / 1.5).ceil() as usize).clamp(24, 240);
        let mut left_pts = Vec::with_capacity(steps + 1);
        let mut right_pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let u = i as f64 / steps as f64;
            let (p, tan) = sp.sample_at_fraction(u);
            let n = tan.perp();
            let (wl, wr) = sample_w(u);
            left_pts.push(p + n * wl.max(0.0));
            right_pts.push(p - n * wr.max(0.0));
        }
        right_pts.reverse();
        let mut ring = left_pts;
        ring.extend(right_pts);
        out.push(Subpath::from_polyline(&ring, true));
    }
    Path2D::new(out)
}

/// Built-in Illustrator vector arrowhead styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrowStyle {
    #[default]
    None,
    Stealth,
    Triangle,
    Open,
    Dot,
    Diamond,
    Bar,
}

impl ArrowStyle {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "stealth" | "arrow" => Self::Stealth,
            "triangle" | "tri" => Self::Triangle,
            "open" | "vee" | "v" => Self::Open,
            "dot" | "circle" => Self::Dot,
            "diamond" => Self::Diamond,
            "bar" | "tee" => Self::Bar,
            _ => Self::None,
        }
    }
}

/// Build an arrowhead polygon at `tip` pointing along unit `dir` with base stroke width `stroke_w`.
pub fn build_arrowhead(
    tip: Vec2,
    dir: Vec2,
    style: ArrowStyle,
    stroke_w: f64,
    scale: f64,
    extend_beyond: bool,
) -> Option<Path2D> {
    if style == ArrowStyle::None {
        return None;
    }
    let s = (stroke_w * 3.2 * scale.max(0.2)).max(2.0);
    let d = dir.normalized();
    let n = d.perp();
    let anchor = if extend_beyond { tip + d * s } else { tip };
    let path = match style {
        ArrowStyle::None => return None,
        ArrowStyle::Stealth => clipen_geom::polyline(
            &[
                anchor,
                anchor - d * (s * 1.15) + n * (s * 0.48),
                anchor - d * (s * 0.85),
                anchor - d * (s * 1.15) - n * (s * 0.48),
            ],
            true,
        ),
        ArrowStyle::Triangle => clipen_geom::polyline(
            &[
                anchor,
                anchor - d * s + n * (s * 0.45),
                anchor - d * s - n * (s * 0.45),
            ],
            true,
        ),
        ArrowStyle::Open => {
            let vee = clipen_geom::polyline(
                &[
                    anchor - d * (s * 0.9) + n * (s * 0.45),
                    anchor,
                    anchor - d * (s * 0.9) - n * (s * 0.45),
                ],
                false,
            );
            crate::offset::expand_stroke(&vee, stroke_w.max(0.6), CapStyle::Round, JoinStyle::Round, 4.0, &[])
        }
        ArrowStyle::Dot => clipen_geom::circle(anchor - d * (s * 0.35), s * 0.35),
        ArrowStyle::Diamond => clipen_geom::polyline(
            &[
                anchor,
                anchor - d * (s * 0.55) + n * (s * 0.38),
                anchor - d * (s * 1.1),
                anchor - d * (s * 0.55) - n * (s * 0.38),
            ],
            true,
        ),
        ArrowStyle::Bar => clipen_geom::rect_3pt(
            anchor - n * (s * 0.55) - d * (stroke_w * 0.5),
            anchor + n * (s * 0.55) - d * (stroke_w * 0.5),
            stroke_w.max(0.8),
            0.0,
        ),
    };
    Some(path)
}

/// Illustrator `StrokePanel`: align dash/gap lengths cleanly into corners & endpoints.
pub fn corner_aligned_dash(path: &Path2D, dash: f64, gap: f64) -> Path2D {
    let dash = dash.max(0.2);
    let gap = gap.max(0.2);
    let mut out = Vec::new();
    for sp in &path.subpaths {
        for seg in &sp.segments {
            let len = seg.length();
            if len <= dash * 1.5 {
                out.push(Subpath::new(vec![seg.clone()], false));
                continue;
            }
            // Fit N dashes and (N-1) gaps cleanly from start to end of each corner-bounded segment
            let n = (((len + gap) / (dash + gap)).round() as usize).max(2);
            let scale = len / (n as f64 * dash + (n - 1) as f64 * gap);
            let d_adj = dash * scale;
            let g_adj = gap * scale;
            let single = Subpath::new(vec![seg.clone()], false);
            for k in 0..n {
                let s0 = (k as f64 * (d_adj + g_adj)) / len;
                let s1 = ((k as f64 * (d_adj + g_adj) + d_adj) / len).min(1.0);
                let mut pts = Vec::with_capacity(6);
                for i in 0..=4 {
                    let u = s0 + (s1 - s0) * (f64::from(i) / 4.0);
                    pts.push(single.sample_at_fraction(u).0);
                }
                out.push(Subpath::from_polyline(&pts, false));
            }
        }
    }
    Path2D::new(out)
}

/// Illustrator Calligraphic Brush: sweep an oriented elliptical nib (`angle_deg`, `roundness` in `0.05..=1.0`, `size`)
/// along every curve in `path`.
pub fn brush_calligraphic(path: &Path2D, angle_deg: f64, roundness: f64, size: f64) -> Path2D {
    let a = (size * 0.5).max(0.25);
    let b = (a * roundness.clamp(0.05, 1.0)).max(0.1);
    let phi = angle_deg.to_radians();
    let e1 = Vec2::from_angle(phi);
    let e2 = e1.perp();

    // Support point of rotated ellipse `(a, b)` in unit normal direction `n`:
    let support = |n: Vec2| -> Vec2 {
        let nx = n.dot(e1);
        let ny = n.dot(e2);
        let denom = (a * a * nx * nx + b * b * ny * ny).sqrt().max(1e-12);
        e1 * (a * a * nx / denom) + e2 * (b * b * ny / denom)
    };

    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let steps = ((sp.length() / 1.5).ceil() as usize).clamp(24, 240);
        let mut left = Vec::with_capacity(steps + 1);
        let mut right = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let u = i as f64 / steps as f64;
            let (p, tan) = sp.sample_at_fraction(u);
            let n = tan.perp();
            let s = support(n);
            left.push(p + s);
            right.push(p - s);
        }
        right.reverse();
        let mut ring = left;
        ring.extend(right);
        out.push(Subpath::from_polyline(&ring, true));
    }
    Path2D::new(out)
}

/// Illustrator Art Brush with optional 9-slice `Stretch Between Guides` (`guide_start`, `guide_end` in `0..=1`)
/// so start/end tips never distort while the middle section stretches along `backbone`.
pub fn brush_art(
    art: &Path2D,
    backbone: &Path2D,
    guide_start: f64,
    guide_end: f64,
    flip_across: bool,
) -> Path2D {
    let Some(target) = backbone.subpaths.first() else {
        return art.clone();
    };
    let bb = art.bbox();
    if bb.is_empty() || bb.width() < 1e-9 {
        return art.clone();
    }
    let w = bb.width();
    let mid_y = bb.center().y;
    let t_len = target.length().max(1e-9);
    let g0 = guide_start.clamp(0.0, 0.45);
    let g1 = guide_end.clamp(g0 + 0.05, 1.0);
    let head_len = g0 * w;
    let tail_len = (1.0 - g1) * w;
    let stretch_len = (t_len - head_len - tail_len).max(t_len * 0.1);
    let flip = if flip_across { -1.0 } else { 1.0 };

    let map_pt = |p: Vec2| -> Vec2 {
        let raw_u = ((p.x - bb.min.x) / w).clamp(0.0, 1.0);
        let s = if raw_u <= g0 {
            raw_u * w
        } else if raw_u >= g1 {
            head_len + stretch_len + (raw_u - g1) * w
        } else {
            head_len + ((raw_u - g0) / (g1 - g0)) * stretch_len
        };
        let u = (s / t_len).clamp(0.0, 1.0);
        let off = (p.y - mid_y) * flip;
        let (tp, tt) = target.sample_at_fraction(u);
        tp + tt.perp() * off
    };

    let mut out = Vec::with_capacity(art.subpaths.len());
    for sp in &art.subpaths {
        let mut segs = Vec::new();
        for c in sp.to_cubics(0.05) {
            let pieces = ((c.length() / (w * 0.08)).ceil() as usize).clamp(2, 10);
            for k in 0..pieces {
                let t0 = k as f64 / pieces as f64;
                let t1 = (k + 1) as f64 / pieces as f64;
                let sub = c.subsegment(t0, t1);
                segs.push(Segment::Cubic(CubicBez::new(
                    map_pt(sub.p0),
                    map_pt(sub.p1),
                    map_pt(sub.p2),
                    map_pt(sub.p3),
                )));
            }
        }
        out.push(Subpath::new(segs, sp.closed));
    }
    Path2D::new(out)
}

/// Illustrator Scatter Brush: deterministically scatter `art` along `backbone` with seeded random
/// size, spacing, normal scatter, and rotation (relative to path or page).
#[allow(clippy::too_many_arguments)]
pub fn brush_scatter(
    art: &Path2D,
    backbone: &Path2D,
    count: usize,
    size_range: (f64, f64),
    scatter_range: (f64, f64),
    rot_deg_range: (f64, f64),
    align_to_path: bool,
    seed: u64,
) -> Path2D {
    let Some(target) = backbone.subpaths.first() else {
        return art.clone();
    };
    let n = count.max(2);
    let src_c = art.bbox().center();
    let mut rng = SplitMix::new(seed);
    let mut out = Path2D::default();

    for i in 0..n {
        let u = (i as f64 / (n - 1) as f64).clamp(0.0, 1.0);
        let (pos, tan) = target.sample_at_fraction(u);
        let sc = rng.range(size_range.0, size_range.1);
        let lat = rng.range(scatter_range.0, scatter_range.1);
        let extra_rot = rng.range(rot_deg_range.0, rot_deg_range.1).to_radians();
        let base_rot = if align_to_path { tan.angle() } else { 0.0 };
        let dst = pos + tan.perp() * lat;
        let xf = Affine2::translate(dst.x, dst.y)
            .then(Affine2::rotate(base_rot + extra_rot))
            .then(Affine2::scale(sc, sc))
            .then(Affine2::translate(-src_c.x, -src_c.y));
        out.extend(art.transform(xf));
    }
    out
}

/// Illustrator `ScribbleFillUIOptions.eve`: organic continuous zigzag scribble fill clipped inside `path`.
#[allow(clippy::too_many_arguments)]
pub fn scribble_fill(
    path: &Path2D,
    angle_deg: f64,
    spacing: f64,
    curviness: f64,
    variation: f64,
    seed: u64,
) -> Path2D {
    let polys: Vec<Vec<Vec2>> = path
        .subpaths
        .iter()
        .filter(|s| s.closed)
        .map(|s| s.flatten(0.15))
        .filter(|p| p.len() >= 3)
        .collect();
    if polys.is_empty() {
        return Path2D::default();
    }
    let spacing = spacing.max(0.5);
    let rad = angle_deg.to_radians();
    let dir = Vec2::from_angle(rad);
    let norm = dir.perp();
    let mut rng = SplitMix::new(seed ^ 0x5A17_9921);

    let mut min_n = f64::INFINITY;
    let mut max_n = f64::NEG_INFINITY;
    for poly in &polys {
        for &p in poly {
            let pn = p.dot(norm);
            min_n = min_n.min(pn);
            max_n = max_n.max(pn);
        }
    }

    let mut chain: Vec<Vec2> = Vec::new();
    let mut n_val = min_n + spacing * 0.5;
    let mut flip = false;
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
                    ts.push(a.lerp(b, frac).dot(dir));
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        for pair in ts.chunks_exact(2) {
            let mut p0 = dir * pair[0] + norm * n_val;
            let mut p1 = dir * pair[1] + norm * n_val;
            let mid = (p0 + p1) * 0.5;
            let mut inside = false;
            for poly in &polys {
                if point_in_poly_even_odd(mid, poly) {
                    inside = !inside;
                }
            }
            if !inside {
                continue;
            }
            if variation > 1e-4 {
                p0 += dir * rng.range(-variation, variation) + norm * rng.range(-variation * 0.3, variation * 0.3);
                p1 += dir * rng.range(-variation, variation) + norm * rng.range(-variation * 0.3, variation * 0.3);
            }
            if flip {
                chain.push(p1);
                chain.push(p0);
            } else {
                chain.push(p0);
                chain.push(p1);
            }
            flip = !flip;
        }
        let jitter = if variation > 0.0 {
            rng.range(-0.15, 0.15)
        } else {
            0.0
        };
        n_val += spacing * (1.0 + jitter);
    }

    if chain.len() < 2 {
        return Path2D::default();
    }
    if curviness > 0.05 {
        curve_through(&chain, None, false)
    } else {
        Path2D::from_subpath(Subpath::from_polyline(&chain, false))
    }
}

/// Illustrator `TransformEachUI.eve`: independent per-subpath scale/move/rotate/reflect with optional randomness & copies.
#[allow(clippy::too_many_arguments)]
pub fn transform_each(
    path: &Path2D,
    scale: (f64, f64),
    delta: Vec2,
    rot_deg: f64,
    reflect_x: bool,
    reflect_y: bool,
    random: bool,
    copies: usize,
    seed: u64,
) -> Path2D {
    let mut rng = SplitMix::new(seed ^ 0xBEEF_1234);
    let mut out = Path2D::default();
    let total_passes = copies.max(1);

    for sp in &path.subpaths {
        let base_c = sp.bbox().center();
        for pass in 0..total_passes {
            let k = if total_passes == 1 { 1.0 } else { pass as f64 };
            let (sx, sy, dx, dy, ang) = if random {
                let f = rng.range(0.0, 1.0);
                (
                    1.0 + (scale.0 - 1.0) * f,
                    1.0 + (scale.1 - 1.0) * rng.range(0.0, 1.0),
                    delta.x * rng.range(-1.0, 1.0),
                    delta.y * rng.range(-1.0, 1.0),
                    (rot_deg * rng.range(-1.0, 1.0)).to_radians(),
                )
            } else {
                (
                    scale.0.powf(k),
                    scale.1.powf(k),
                    delta.x * k,
                    delta.y * k,
                    (rot_deg * k).to_radians(),
                )
            };
            let rx = if reflect_x { -1.0 } else { 1.0 };
            let ry = if reflect_y { -1.0 } else { 1.0 };
            let xf = Affine2::translate(base_c.x + dx, base_c.y + dy)
                .then(Affine2::rotate(ang))
                .then(Affine2::scale(sx * rx, sy * ry))
                .then(Affine2::translate(-base_c.x, -base_c.y));
            out.subpaths.push(sp.transform(xf));
        }
    }
    out
}

/// Illustrator `Tweak.eve`: independently perturb anchors, incoming handles, and outgoing handles.
pub fn tweak_path(
    path: &Path2D,
    hx: f64,
    hy: f64,
    anchors: bool,
    in_handles: bool,
    out_handles: bool,
    seed: u64,
) -> Path2D {
    let mut rng = SplitMix::new(seed ^ 0x77EA_1111);
    let mut out = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let cubics = sp.to_cubics(DEFAULT_CUBIC_TOL);
        let n = cubics.len();
        if n == 0 {
            continue;
        }
        let mut anchor_shifts: Vec<Vec2> = (0..=n)
            .map(|_| {
                if anchors {
                    Vec2::new(rng.range(-hx, hx), rng.range(-hy, hy))
                } else {
                    Vec2::ZERO
                }
            })
            .collect();
        if sp.closed {
            anchor_shifts[n] = anchor_shifts[0];
        }
        let mut segs = Vec::with_capacity(n);
        for (i, &c) in cubics.iter().enumerate() {
            let p0 = c.p0 + anchor_shifts[i];
            let p3 = c.p3 + anchor_shifts[i + 1];
            let p1 = c.p1
                + if out_handles {
                    Vec2::new(rng.range(-hx, hx), rng.range(-hy, hy))
                } else {
                    Vec2::ZERO
                };
            let p2 = c.p2
                + if in_handles {
                    Vec2::new(rng.range(-hx, hx), rng.range(-hy, hy))
                } else {
                    Vec2::ZERO
                };
            segs.push(Segment::Cubic(CubicBez::new(p0, p1, p2, p3)));
        }
        out.push(Subpath::new(segs, sp.closed));
    }
    Path2D::new(out)
}

/// Tile layout type matching Illustrator's `GridRepeatPopupPanel.eve` & `PatternOptions.eve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TileType {
    #[default]
    Grid,
    BrickRow,
    BrickCol,
    HexRow,
    HexCol,
}

impl TileType {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "brick_row" | "brick" => Self::BrickRow,
            "brick_col" => Self::BrickCol,
            "hex_row" | "hex" => Self::HexRow,
            "hex_col" => Self::HexCol,
            _ => Self::Grid,
        }
    }
}

/// Flip mode for alternating rows/columns in Illustrator's Repeat Grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlipMode {
    #[default]
    None,
    Horizontal,
    Vertical,
}

impl FlipMode {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "h" | "x" | "horizontal" => Self::Horizontal,
            "v" | "y" | "vertical" => Self::Vertical,
            _ => Self::None,
        }
    }
}

/// Illustrator Repeat Grid / Wallpaper Pattern generator (`Grid`, `BrickRow`, `BrickCol`, `HexRow`, `HexCol`
/// + brick offset + row/column flips).
#[allow(clippy::too_many_arguments)]
pub fn repeat_grid(
    path: &Path2D,
    nx: usize,
    ny: usize,
    dx: f64,
    dy: f64,
    tile: TileType,
    brick_offset: f64,
    flip_row: FlipMode,
    flip_col: FlipMode,
) -> Path2D {
    let center = path.bbox().center();
    let mut out = Path2D::default();
    let hex_y = dy * 0.866_025_4;
    let hex_x = dx * 0.866_025_4;

    for r in 0..ny.max(1) {
        for c in 0..nx.max(1) {
            let (tx, ty) = match tile {
                TileType::Grid => (c as f64 * dx, r as f64 * dy),
                TileType::BrickRow => (
                    c as f64 * dx + if r % 2 == 1 { dx * brick_offset } else { 0.0 },
                    r as f64 * dy,
                ),
                TileType::BrickCol => (
                    c as f64 * dx,
                    r as f64 * dy + if c % 2 == 1 { dy * brick_offset } else { 0.0 },
                ),
                TileType::HexRow => (
                    c as f64 * dx + if r % 2 == 1 { dx * 0.5 } else { 0.0 },
                    r as f64 * hex_y,
                ),
                TileType::HexCol => (
                    c as f64 * hex_x,
                    r as f64 * dy + if c % 2 == 1 { dy * 0.5 } else { 0.0 },
                ),
            };

            let mut sx = 1.0;
            let mut sy = 1.0;
            if r % 2 == 1 {
                match flip_row {
                    FlipMode::Horizontal => sx = -sx,
                    FlipMode::Vertical => sy = -sy,
                    FlipMode::None => {}
                }
            }
            if c % 2 == 1 {
                match flip_col {
                    FlipMode::Horizontal => sx = -sx,
                    FlipMode::Vertical => sy = -sy,
                    FlipMode::None => {}
                }
            }

            let xf = Affine2::translate(center.x + tx, center.y + ty)
                .then(Affine2::scale(sx, sy))
                .then(Affine2::translate(-center.x, -center.y));
            out.extend(path.transform(xf));
        }
    }
    out
}

/// Illustrator Symmetry Repeat: mirrors `path` across an axis passing through `center` at `axis_deg`,
/// optionally clipping geometry crossing the symmetry plane so halves join cleanly without overlap.
pub fn symmetry_repeat(path: &Path2D, center: Vec2, axis_deg: f64, clip_centerline: bool) -> Path2D {
    let dir = Vec2::from_angle(axis_deg.to_radians());
    let p1 = center + dir;
    let source = if clip_centerline {
        let bb = path.bbox();
        let span = bb.width().hypot(bb.height()).max(100.0) * 4.0;
        let norm = dir.perp();
        // Half-plane clip polygon on the `-norm` side of the axis
        let clip_poly = clipen_geom::polyline(
            &[
                center - dir * span,
                center + dir * span,
                center + dir * span - norm * span,
                center - dir * span - norm * span,
            ],
            true,
        );
        let clipped = boolean_op(path, &clip_poly, BooleanOp::Intersect);
        if clipped.is_empty() {
            path.clone()
        } else {
            clipped
        }
    } else {
        path.clone()
    };

    let mirrored = source.transform(Affine2::mirror_line(center, p1));
    let mut combined = source;
    combined.extend(mirrored);
    combined
}

/// CAD / Illustrator `DimensionUI` linear dimension annotation (witness lines + arrows + dimension line).
pub fn dim_linear(p0: Vec2, p1: Vec2, offset: f64, arrow_size: f64) -> (Path2D, Vec2, f64) {
    let d = p1 - p0;
    let dist = d.length();
    if dist < 1e-9 {
        return (Path2D::default(), p0, 0.0);
    }
    let dir = d / dist;
    let norm = dir.perp();
    let q0 = p0 + norm * offset;
    let q1 = p1 + norm * offset;
    let ext = norm * (offset.signum() * 3.0);

    let mut out = Path2D::new(vec![
        // Witness lines
        Subpath::new(vec![Segment::Line(LineSeg::new(p0 + norm * (offset.signum() * 1.5), q0 + ext))], false),
        Subpath::new(vec![Segment::Line(LineSeg::new(p1 + norm * (offset.signum() * 1.5), q1 + ext))], false),
        // Dimension line
        Subpath::new(vec![Segment::Line(LineSeg::new(q0, q1))], false),
    ]);
    if let Some(a0) = build_arrowhead(q0, -dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false) {
        out.extend(a0);
    }
    if let Some(a1) = build_arrowhead(q1, dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false) {
        out.extend(a1);
    }
    let label_pos = (q0 + q1) * 0.5 + norm * (offset.signum() * 4.5);
    (out, label_pos, dist)
}

/// ISO/ANSI mechanical drafting centermark crosshair with inner cross and outer extensions.
pub fn centermark(center: Vec2, r: f64, ext: f64) -> Path2D {
    let r = r.abs().max(1.0);
    let inner = (r * 0.28).clamp(1.2, 4.0);
    let gap = (r * 0.14).clamp(0.8, 2.2);
    let outer = r + ext.max(0.0);
    let seg = |a: Vec2, b: Vec2| Subpath::new(vec![Segment::Line(LineSeg::new(a, b))], false);
    let mut subs = vec![
        seg(center - Vec2::new(inner, 0.0), center + Vec2::new(inner, 0.0)),
        seg(center - Vec2::new(0.0, inner), center + Vec2::new(0.0, inner)),
    ];
    if outer > inner + gap + 0.5 {
        subs.push(seg(center + Vec2::new(inner + gap, 0.0), center + Vec2::new(outer, 0.0)));
        subs.push(seg(center - Vec2::new(inner + gap, 0.0), center - Vec2::new(outer, 0.0)));
        subs.push(seg(center + Vec2::new(0.0, inner + gap), center + Vec2::new(0.0, outer)));
        subs.push(seg(center - Vec2::new(0.0, inner + gap), center - Vec2::new(0.0, outer)));
    }
    Path2D::new(subs)
}

/// Engineering callout leader line (`target` -> `elbow` -> horizontal shoulder) with stealth arrowhead.
pub fn callout_leader(
    target: Vec2,
    elbow: Vec2,
    shoulder_dx: f64,
    arrow_size: f64,
) -> (Path2D, Vec2) {
    let dir = (elbow - target).normalized();
    let shoulder_end = elbow + Vec2::new(shoulder_dx, 0.0);
    let mut out = Path2D::new(vec![Subpath::new(
        vec![
            Segment::Line(LineSeg::new(target, elbow)),
            Segment::Line(LineSeg::new(elbow, shoulder_end)),
        ],
        false,
    )]);
    if dir.length_sq() > 1e-12 {
        if let Some(ah) =
            build_arrowhead(target, -dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false)
        {
            out.extend(ah);
        }
    }
    let label_pos = Vec2::new(
        elbow.x + shoulder_dx * 0.5,
        elbow.y - (arrow_size * 0.9).max(2.5),
    );
    (out, label_pos)
}

/// Radial (`R`) or diameter (`D`) CAD dimension annotation with arrowhead(s), center cross, and label anchor.
pub fn dim_radial(
    center: Vec2,
    r: f64,
    angle_deg: f64,
    arrow_size: f64,
    is_diameter: bool,
) -> (Path2D, Vec2, f64) {
    let r = r.abs().max(1e-3);
    let dir = Vec2::from_angle(angle_deg.to_radians());
    let rim = center + dir * r;
    let tail = rim + dir * (arrow_size * 3.2).max(8.0);
    let shoulder_dir = if dir.x >= 0.0 { 1.0 } else { -1.0 };
    let shoulder_len = (arrow_size * 4.5).max(12.0) * shoulder_dir;
    let shoulder_end = tail + Vec2::new(shoulder_len, 0.0);

    let mut out = Path2D::default();
    if is_diameter {
        let opp = center - dir * r;
        out.subpaths.push(Subpath::new(
            vec![
                Segment::Line(LineSeg::new(opp, tail)),
                Segment::Line(LineSeg::new(tail, shoulder_end)),
            ],
            false,
        ));
        if let Some(a0) =
            build_arrowhead(opp, -dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false)
        {
            out.extend(a0);
        }
        if let Some(a1) =
            build_arrowhead(rim, dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false)
        {
            out.extend(a1);
        }
    } else {
        let cr = (arrow_size * 0.55).max(1.4);
        out.subpaths.push(Subpath::new(
            vec![Segment::Line(LineSeg::new(
                center - Vec2::new(cr, 0.0),
                center + Vec2::new(cr, 0.0),
            ))],
            false,
        ));
        out.subpaths.push(Subpath::new(
            vec![Segment::Line(LineSeg::new(
                center - Vec2::new(0.0, cr),
                center + Vec2::new(0.0, cr),
            ))],
            false,
        ));
        out.subpaths.push(Subpath::new(
            vec![
                Segment::Line(LineSeg::new(center, tail)),
                Segment::Line(LineSeg::new(tail, shoulder_end)),
            ],
            false,
        ));
        if let Some(a1) =
            build_arrowhead(rim, dir, ArrowStyle::Stealth, arrow_size * 0.35, 1.0, false)
        {
            out.extend(a1);
        }
    }
    let label_pos = Vec2::new(
        tail.x + shoulder_len * 0.5,
        tail.y - (arrow_size * 0.9).max(2.5),
    );
    let value = if is_diameter { 2.0 * r } else { r };
    (out, label_pos, value)
}

/// Angular CAD dimension between rays `vertex -> p1` and `vertex -> p2` at arc radius `radius`.
pub fn dim_angle(
    vertex: Vec2,
    p1: Vec2,
    p2: Vec2,
    radius: f64,
    arrow_size: f64,
) -> (Path2D, Vec2, f64) {
    let d1 = (p1 - vertex).normalized();
    let d2 = (p2 - vertex).normalized();
    let r = radius.abs().max(4.0);
    let a1 = d1.angle();
    let a2 = d2.angle();
    let mut sweep = (a2 - a1).rem_euclid(TAU);
    if sweep > PI {
        sweep -= TAU;
    }

    let mut out = clipen_geom::arc_center(vertex, r, r, 0.0, a1, sweep);
    // Witness ray extensions
    let w_ext = r + (arrow_size * 1.1).max(3.0);
    out.subpaths.push(Subpath::new(
        vec![Segment::Line(LineSeg::new(vertex + d1 * 2.0, vertex + d1 * w_ext))],
        false,
    ));
    out.subpaths.push(Subpath::new(
        vec![Segment::Line(LineSeg::new(vertex + d2 * 2.0, vertex + d2 * w_ext))],
        false,
    ));

    let sgn = if sweep >= 0.0 { 1.0 } else { -1.0 };
    let t1 = Vec2::from_angle(a1 + sgn * PI * 0.5);
    let t2 = Vec2::from_angle(a1 + sweep + sgn * PI * 0.5);
    if let Some(ar1) = build_arrowhead(
        vertex + d1 * r,
        -t1,
        ArrowStyle::Stealth,
        arrow_size * 0.35,
        1.0,
        false,
    ) {
        out.extend(ar1);
    }
    if let Some(ar2) = build_arrowhead(
        vertex + d2 * r,
        t2,
        ArrowStyle::Stealth,
        arrow_size * 0.35,
        1.0,
        false,
    ) {
        out.extend(ar2);
    }

    let mid_a = a1 + sweep * 0.5;
    let label_pos = vertex + Vec2::from_angle(mid_a) * (r + (arrow_size * 1.9).max(5.5));
    (out, label_pos, sweep.abs().to_degrees())
}

/// Deterministic SplitMix64 PRNG.
struct SplitMix(u64);

impl SplitMix {
    const fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_unit()
    }
}

#[allow(dead_code)]
fn _keep_consts() -> (f64, f64) {
    (PI, TAU)
}
