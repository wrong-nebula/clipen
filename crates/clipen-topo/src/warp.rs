//! All 15 Adobe Illustrator Envelope Warp deformations (`WarpOptionsUI.eve`):
//! `Arc`, `ArcLower`, `ArcUpper`, `Arch`, `Bulge`, `ShellLower`, `ShellUpper`,
//! `Flag`, `Wave`, `Fish`, `Rise`, `Fisheye`, `Inflate`, `Squeeze`, `Twist`.
//!
//! Pure 2D closed-form analytic diffeomorphisms over subdivided cubic Beziers
//! — zero rasterization, 100% crisp SVG / PDF / AI / DXF vectors.

use std::f64::consts::PI;

use clipen_geom::{CubicBez, Path2D, Segment, Subpath, Vec2};

/// Illustrator's 15 canonical Envelope Warp styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WarpStyle {
    #[default]
    Arc,
    ArcLower,
    ArcUpper,
    Arch,
    Bulge,
    ShellLower,
    ShellUpper,
    Flag,
    Wave,
    Fish,
    Rise,
    Fisheye,
    Inflate,
    Squeeze,
    Twist,
}

impl WarpStyle {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "arc" => Some(Self::Arc),
            "arc_lower" | "arclower" => Some(Self::ArcLower),
            "arc_upper" | "arcupper" => Some(Self::ArcUpper),
            "arch" => Some(Self::Arch),
            "bulge" => Some(Self::Bulge),
            "shell_lower" | "shelllower" => Some(Self::ShellLower),
            "shell_upper" | "shellupper" => Some(Self::ShellUpper),
            "flag" => Some(Self::Flag),
            "wave" => Some(Self::Wave),
            "fish" => Some(Self::Fish),
            "rise" => Some(Self::Rise),
            "fisheye" => Some(Self::Fisheye),
            "inflate" => Some(Self::Inflate),
            "squeeze" => Some(Self::Squeeze),
            "twist" => Some(Self::Twist),
            _ => None,
        }
    }
}

/// Primary bend orientation axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WarpAxis {
    #[default]
    Horizontal,
    Vertical,
}

/// Parameters matching Illustrator's `WarpOptionsUI.eve`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarpOptions {
    pub style: WarpStyle,
    pub axis: WarpAxis,
    /// Bend percentage in `-100.0..=100.0` (typical: `25.0..60.0`).
    pub bend: f64,
    /// Horizontal perspective distortion in `-100.0..=100.0`.
    pub h_distort: f64,
    /// Vertical perspective distortion in `-100.0..=100.0`.
    pub v_distort: f64,
}

impl Default for WarpOptions {
    fn default() -> Self {
        Self {
            style: WarpStyle::Arc,
            axis: WarpAxis::Horizontal,
            bend: 40.0,
            h_distort: 0.0,
            v_distort: 0.0,
        }
    }
}

/// Apply an Illustrator Envelope Warp analytically to all curves of `path`.
pub fn warp_path(path: &Path2D, opts: WarpOptions) -> Path2D {
    let bb = path.bbox();
    if bb.is_empty() || bb.width() < 1e-9 || bb.height() < 1e-9 {
        return path.clone();
    }
    let center = bb.center();
    let half_w = (bb.width() * 0.5).max(1e-9);
    let half_h = (bb.height() * 0.5).max(1e-9);
    let bend = (opts.bend / 100.0).clamp(-1.5, 1.5);
    let hd = (opts.h_distort / 100.0).clamp(-1.0, 1.0);
    let vd = (opts.v_distort / 100.0).clamp(-1.0, 1.0);
    let diag = bb.width().hypot(bb.height());

    let map_pt = |p: Vec2| -> Vec2 {
        // Normalize to [-1, 1] x [-1, 1]
        let mut u = (p.x - center.x) / half_w;
        let mut v = (p.y - center.y) / half_h;

        if opts.axis == WarpAxis::Vertical {
            std::mem::swap(&mut u, &mut v);
        }

        // Apply horizontal & vertical perspective distortion first
        let scale_y = 1.0 + hd * 0.55 * u;
        let scale_x = 1.0 + vd * 0.55 * v;
        u *= scale_x;
        v *= scale_y;

        let (wu, wv) = eval_warp_uv(u, v, opts.style, bend);

        let (fu, fv) = if opts.axis == WarpAxis::Vertical {
            (wv, wu)
        } else {
            (wu, wv)
        };
        Vec2::new(center.x + fu * half_w, center.y + fv * half_h)
    };

    let mut out_subpaths = Vec::with_capacity(path.subpaths.len());
    for sp in &path.subpaths {
        let mut segs = Vec::new();
        for c in sp.to_cubics(0.05) {
            // Subdivide long spans so curved warp stays smooth and exact
            let pieces = ((c.length() / (diag * 0.06)).ceil() as usize).clamp(2, 10);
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
        out_subpaths.push(Subpath::new(segs, sp.closed));
    }
    Path2D::new(out_subpaths)
}

fn eval_warp_uv(u: f64, v: f64, style: WarpStyle, b: f64) -> (f64, f64) {
    let arch_curve = 1.0 - u * u;
    match style {
        WarpStyle::Arc => {
            if b.abs() < 1e-6 {
                return (u, v);
            }
            let theta = u * b * PI * 0.5;
            let r_base = 1.0 / (b * PI * 0.5);
            let r = r_base - v * 0.5;
            let nu = r * theta.sin();
            let nv = (r_base - r * theta.cos()) * 2.0 - v * 0.0;
            // Smooth blend with linear coordinate near center
            (nu, nv + v * (1.0 - (b * PI * 0.5).sin().abs().min(1.0) * 0.15))
        }
        WarpStyle::ArcLower => {
            let weight = (v + 1.0) * 0.5;
            (u, v + b * 0.85 * arch_curve * weight)
        }
        WarpStyle::ArcUpper => {
            let weight = (1.0 - v) * 0.5;
            (u, v - b * 0.85 * arch_curve * weight)
        }
        WarpStyle::Arch => (u, v - b * 0.85 * arch_curve),
        WarpStyle::Bulge => (u, v * (1.0 + b * 0.75 * arch_curve)),
        WarpStyle::ShellLower => {
            let weight = (v + 1.0) * 0.5;
            let theta = u * b * PI * 0.35 * weight;
            let nu = u * (1.0 + b * 0.25 * weight);
            let nv = v + b * 0.8 * arch_curve * weight + theta.sin() * 0.05;
            (nu, nv)
        }
        WarpStyle::ShellUpper => {
            let weight = (1.0 - v) * 0.5;
            let nu = u * (1.0 + b * 0.25 * weight);
            let nv = v - b * 0.8 * arch_curve * weight;
            (nu, nv)
        }
        WarpStyle::Flag => (u, v - b * 0.65 * (u * PI).sin()),
        WarpStyle::Wave => (u, v - b * 0.55 * (u * PI * 1.5).sin() * (1.0 - 0.15 * v * v)),
        WarpStyle::Fish => {
            let env = (1.0 - u * u) * (u + 0.35);
            (u, v * (1.0 + b * 0.85 * (u * PI * 0.75).cos() - b * 0.35 * env))
        }
        WarpStyle::Rise => (u, v - b * 0.65 * (0.5 * u + 0.25 * (u * PI * 0.5).sin())),
        WarpStyle::Fisheye => {
            let r2 = (u * u + v * v).min(2.0);
            let factor = 1.0 + b * 0.65 * (1.0 - r2 * 0.5);
            (u * factor, v * factor)
        }
        WarpStyle::Inflate => {
            let fx = 1.0 + b * 0.55 * (1.0 - v * v);
            let fy = 1.0 + b * 0.55 * (1.0 - u * u);
            (u * fx, v * fy)
        }
        WarpStyle::Squeeze => {
            let fx = 1.0 - b * 0.45 * (1.0 - v * v);
            let fy = 1.0 + b * 0.45 * (1.0 - u * u);
            (u * fx, v * fy)
        }
        WarpStyle::Twist => {
            let r = u.hypot(v);
            let ang = b * PI * 0.75 * (1.0 - r * 0.45).max(0.0);
            let (s, c) = ang.sin_cos();
            (u * c - v * s, u * s + v * c)
        }
    }
}
