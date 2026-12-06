//! Native ISO 32000 PDF/AI vector shading objects (`/ShadingType 2` Axial & `/ShadingType 3` Radial)
//! with OKLab-resampled stitched `/FunctionType 3` color ramps.
//! Shared by both [`crate::pdf`] and [`crate::ai`].

use std::fmt::Write as _;

use clipen_geom::Affine2;
use clipen_scene::{Color, GradientInterp, GradientStop, Paint};

/// Collects PDF shading dictionary strings (`/Sh1`, `/Sh2`, ...) for a page or document.
#[derive(Debug, Default, Clone)]
pub struct ShadingTable {
    /// Each entry is `(resource_name, shading_dict_body)`.
    pub entries: Vec<(String, String)>,
}

impl ShadingTable {
    /// Register a gradient [`Paint`] transformed by `xf` (document -> PDF points) and return its
    /// shading resource name (e.g. `"Sh1"`), or `None` if `paint` is solid/none.
    pub fn register(&mut self, paint: &Paint, xf: Affine2) -> Option<String> {
        let dict = match paint {
            Paint::LinearGradient {
                p0,
                p1,
                stops,
                interp,
            } => {
                let q0 = xf.apply(*p0);
                let q1 = xf.apply(*p1);
                let func = build_color_ramp_fn(stops, *interp);
                format!(
                    "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{:.3} {:.3} {:.3} {:.3}] /Extend [true true] /Function {func} >>",
                    q0.x, q0.y, q1.x, q1.y
                )
            }
            Paint::RadialGradient {
                center,
                radius,
                focal,
                stops,
                interp,
            } => {
                let c = xf.apply(*center);
                let f = xf.apply(focal.unwrap_or(*center));
                let scale = (xf.m[0].hypot(xf.m[1]) + xf.m[2].hypot(xf.m[3])) * 0.5;
                let r = (*radius * scale).max(0.01);
                let func = build_color_ramp_fn(stops, *interp);
                format!(
                    "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [{:.3} {:.3} 0.000 {:.3} {:.3} {:.3}] /Extend [true true] /Function {func} >>",
                    f.x, f.y, c.x, c.y, r
                )
            }
            Paint::FreeformGradient { points } if points.len() >= 2 => {
                // Smooth multi-stop axial shading across the primary freeform span
                let mut best = (0usize, 1usize, -1.0_f64);
                for i in 0..points.len() {
                    for j in (i + 1)..points.len() {
                        let d2 = points[i].pos.dist_sq(points[j].pos);
                        if d2 > best.2 {
                            best = (i, j, d2);
                        }
                    }
                }
                let q0 = xf.apply(points[best.0].pos);
                let q1 = xf.apply(points[best.1].pos);
                let mut stops = vec![GradientStop::new(0.0, points[best.0].color)];
                if points.len() >= 3 {
                    let mid_idx = (0..points.len())
                        .find(|&k| k != best.0 && k != best.1)
                        .unwrap_or(0);
                    stops.push(GradientStop::new(0.5, points[mid_idx].color));
                }
                stops.push(GradientStop::new(1.0, points[best.1].color));
                let func = build_color_ramp_fn(&stops, GradientInterp::Perceptual);
                format!(
                    "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{:.3} {:.3} {:.3} {:.3}] /Extend [true true] /Function {func} >>",
                    q0.x, q0.y, q1.x, q1.y
                )
            }
            _ => return None,
        };
        let name = format!("Sh{}", self.entries.len() + 1);
        self.entries.push((name.clone(), dict));
        Some(name)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Resample gradient stops (using OKLab when perceptual) and encode as a PDF Type 2 or stitched Type 3 function.
fn build_color_ramp_fn(stops: &[GradientStop], interp: GradientInterp) -> String {
    if stops.is_empty() {
        return "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [0 0 0] /N 1 >>".to_owned();
    }
    if stops.len() == 1 {
        let c = stops[0].color;
        return format!(
            "<< /FunctionType 2 /Domain [0 1] /C0 [{:.4} {:.4} {:.4}] /C1 [{:.4} {:.4} {:.4}] /N 1 >>",
            c.r, c.g, c.b, c.r, c.g, c.b
        );
    }

    // Build sampled stops (7 segments for smooth OKLab perceptual curves, exact for classic)
    let sampled: Vec<(f64, Color)> = if interp == GradientInterp::Perceptual {
        let n = 6usize;
        (0..=n)
            .map(|i| {
                let t = (i as f64) / (n as f64);
                (t, sample_stops(stops, t, interp))
            })
            .collect()
    } else {
        stops.iter().map(|s| (s.offset.clamp(0.0, 1.0), s.color)).collect()
    };

    if sampled.len() == 2 {
        let c0 = sampled[0].1;
        let c1 = sampled[1].1;
        return format!(
            "<< /FunctionType 2 /Domain [0 1] /C0 [{:.4} {:.4} {:.4}] /C1 [{:.4} {:.4} {:.4}] /N 1 >>",
            c0.r, c0.g, c0.b, c1.r, c1.g, c1.b
        );
    }

    let segs = sampled.len() - 1;
    let mut funcs = String::from("[ ");
    let mut bounds = String::from("[ ");
    let mut encode = String::from("[ ");
    for i in 0..segs {
        let c0 = sampled[i].1;
        let c1 = sampled[i + 1].1;
        let _ = write!(
            funcs,
            "<< /FunctionType 2 /Domain [0 1] /C0 [{:.4} {:.4} {:.4}] /C1 [{:.4} {:.4} {:.4}] /N 1 >> ",
            c0.r, c0.g, c0.b, c1.r, c1.g, c1.b
        );
        if i + 1 < segs {
            let _ = write!(bounds, "{:.4} ", sampled[i + 1].0);
        }
        encode.push_str("0 1 ");
    }
    funcs.push(']');
    bounds.push(']');
    encode.push(']');
    format!(
        "<< /FunctionType 3 /Domain [0 1] /Functions {funcs} /Bounds {bounds} /Encode {encode} >>"
    )
}

fn sample_stops(stops: &[GradientStop], t: f64, interp: GradientInterp) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0].offset {
        return stops[0].color;
    }
    for w in stops.windows(2) {
        let a = w[0];
        let b = w[1];
        if t <= b.offset {
            let span = (b.offset - a.offset).max(1e-9);
            let mut u = ((t - a.offset) / span).clamp(0.0, 1.0);
            let mid = a.midpoint.clamp(0.05, 0.95);
            if (mid - 0.5).abs() > 1e-4 {
                u = u.powf(0.5_f64.ln() / mid.ln());
            }
            return match interp {
                GradientInterp::Classic => a.color.lerp(b.color, u),
                GradientInterp::Perceptual => a.color.lerp_oklab(b.color, u),
            };
        }
    }
    stops[stops.len() - 1].color
}
