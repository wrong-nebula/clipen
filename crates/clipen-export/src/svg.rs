//! Clean semantic & SVGOMG-class compact SVG 1.1 exporter
//! (supports `<style>` CSS class deduplication, `:root` swatch tokens, responsive `viewBox`,
//! multi-fill/multi-stroke Appearance Stacks, arrowheads, 16 `mix-blend-mode`s, opacity `<mask>`s,
//! and perceptual OKLab gradient stop resampling).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use clipen_geom::{path::DEFAULT_CUBIC_TOL, Path2D, PrimitiveHint, Segment, Subpath};
use clipen_scene::{BlendMode, Document, FillRule, GradientInterp, GradientStop, Paint, StrokeStyle};
use clipen_topo::build_arrowhead;

/// Configuration for SVG output (matches Illustrator 2027 `SVGOMGOptions.eve`).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgOptions {
    pub compact: bool,
    pub precision: usize,
    /// Emit deduplicated `<style>.s0{...}</style>` CSS rules instead of repeated inline attributes.
    pub css_style_tag: bool,
    /// Omit fixed `width`/`height` attributes (pure responsive `viewBox`).
    pub responsive: bool,
    /// Include `:root { --swatch: #hex; }` CSS custom properties for document swatches.
    pub include_swatches_css: bool,
}

impl Default for SvgOptions {
    fn default() -> Self {
        Self {
            compact: false,
            precision: 3,
            css_style_tag: false,
            responsive: false,
            include_swatches_css: true,
        }
    }
}

/// Export a [`Document`] to clean or SVGOMG-compact SVG 1.1 markup.
pub fn export_svg(doc: &Document, opts: SvgOptions) -> String {
    let ab = &doc.artboard;
    let xf = ab.to_svg_transform();
    let unit = ab.units.suffix();
    let nl = if opts.compact { "" } else { "\n" };
    let ind = if opts.compact { "" } else { "  " };

    let mut defs = String::new();
    let mut body = String::new();
    let mut def_id = 0usize;
    let mut css_classes: BTreeMap<String, String> = BTreeMap::new();
    let mut css_order: Vec<(String, String)> = Vec::new();

    if let Some(bg) = ab.background {
        let _ = write!(
            body,
            "{ind}<rect width=\"{}\" height=\"{}\" fill=\"{}\"/>{nl}",
            fmt_num(ab.width, opts.precision),
            fmt_num(ab.height, opts.precision),
            bg.to_hex()
        );
    }

    for shape in &doc.shapes {
        if !shape.visible || shape.path.is_empty() {
            continue;
        }
        let svg_path = shape.path.transform(xf);
        let fill_rule_attr = match shape.fill_rule {
            FillRule::EvenOdd => " fill-rule=\"evenodd\"",
            FillRule::NonZero => "",
        };
        let opacity_attr = if (shape.opacity - 1.0).abs() > 1e-4 {
            format!(" opacity=\"{}\"", fmt_num(shape.opacity, 3))
        } else {
            String::new()
        };
        let blend_style = if shape.blend_mode == BlendMode::Normal {
            String::new()
        } else {
            format!("mix-blend-mode:{};", shape.blend_mode.as_svg())
        };
        let clip_attr = if let Some(clip) = &shape.clip_path {
            def_id += 1;
            let cid = format!("cp{def_id}");
            let clip_d = path_to_svg_d(&clip.transform(xf), opts.precision);
            let _ = write!(
                defs,
                "<clipPath id=\"{cid}\"><path d=\"{clip_d}\"/></clipPath>{nl}"
            );
            format!(" clip-path=\"url(#{cid})\"")
        } else {
            String::new()
        };
        let mask_attr = if let Some((mask_p, invert)) = &shape.opacity_mask {
            def_id += 1;
            let mid = format!("mk{def_id}");
            let mask_d = path_to_svg_d(&mask_p.transform(xf), opts.precision);
            if *invert {
                let _ = write!(
                    defs,
                    "<mask id=\"{mid}\"><rect width=\"100%\" height=\"100%\" fill=\"#fff\"/><path d=\"{mask_d}\" fill=\"#000\"/></mask>{nl}"
                );
            } else {
                let _ = write!(
                    defs,
                    "<mask id=\"{mid}\"><path d=\"{mask_d}\" fill=\"#fff\"/></mask>{nl}"
                );
            }
            format!(" mask=\"url(#{mid})\"")
        } else {
            String::new()
        };

        let id_attr = if opts.compact {
            String::new()
        } else {
            format!(" id=\"{}\"", escape_xml(&shape.name))
        };

        // Primary fill + stroke (plus any extra Appearance Stack layers!)
        let fills: Vec<&Paint> = shape.all_fills().collect();
        let strokes: Vec<&StrokeStyle> = shape.all_strokes().collect();
        let primary_fill = fills.first().copied();
        let primary_stroke = strokes.first().copied();

        let fill_val = primary_fill.map_or_else(
            || "none".to_owned(),
            |p| emit_paint(p, xf, &mut defs, &mut def_id, opts.precision, nl),
        );
        let stroke_attrs = match primary_stroke {
            Some(st) => {
                let sp = emit_paint(&st.paint, xf, &mut defs, &mut def_id, opts.precision, nl);
                format_stroke_attrs(&sp, st, opts.precision)
            }
            None => " stroke=\"none\"".to_owned(),
        };

        let style_or_class = if opts.css_style_tag {
            let mut decl = format!("fill:{fill_val};");
            if let Some(st) = primary_stroke {
                let sp = emit_paint(&st.paint, xf, &mut defs, &mut def_id, opts.precision, nl);
                let _ = write!(decl, "stroke:{sp};stroke-width:{};", fmt_num(st.width, opts.precision));
            } else {
                decl.push_str("stroke:none;");
            }
            decl.push_str(&blend_style);
            let cls = if let Some(existing) = css_classes.get(&decl) {
                existing.clone()
            } else {
                let c = format!("s{}", css_order.len());
                css_classes.insert(decl.clone(), c.clone());
                css_order.push((c.clone(), decl));
                c
            };
            format!(" class=\"{cls}\"")
        } else {
            let b_attr = if blend_style.is_empty() {
                String::new()
            } else {
                format!(" style=\"{blend_style}\"")
            };
            format!(" fill=\"{fill_val}\"{stroke_attrs}{b_attr}")
        };

        let extra_attrs = format!("{fill_rule_attr}{opacity_attr}{clip_attr}{mask_attr}");

        // Emit exact <circle> or <ellipse> when single unmodified primitive
        let mut emitted_prim = false;
        if svg_path.subpaths.len() == 1 {
            match svg_path.subpaths[0].hint {
                PrimitiveHint::Circle { center, radius } => {
                    let _ = write!(
                        body,
                        "{ind}<circle{id_attr} cx=\"{}\" cy=\"{}\" r=\"{}\"{style_or_class}{extra_attrs}/>{nl}",
                        fmt_num(center.x, opts.precision),
                        fmt_num(center.y, opts.precision),
                        fmt_num(radius, opts.precision),
                    );
                    emitted_prim = true;
                }
                PrimitiveHint::Ellipse {
                    center,
                    rx,
                    ry,
                    rot_rad,
                } if rot_rad.abs() < 1e-6 => {
                    let _ = write!(
                        body,
                        "{ind}<ellipse{id_attr} cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"{style_or_class}{extra_attrs}/>{nl}",
                        fmt_num(center.x, opts.precision),
                        fmt_num(center.y, opts.precision),
                        fmt_num(rx, opts.precision),
                        fmt_num(ry, opts.precision),
                    );
                    emitted_prim = true;
                }
                _ => {}
            }
        }
        let cached_d = if emitted_prim {
            String::new()
        } else {
            let d = path_to_svg_d(&svg_path, opts.precision);
            let _ = write!(
                body,
                "{ind}<path{id_attr} d=\"{d}\"{style_or_class}{extra_attrs}/>{nl}"
            );
            d
        };

        // Emit any additional fills in the Appearance Stack
        for extra_f in fills.iter().skip(1) {
            let d = if cached_d.is_empty() {
                path_to_svg_d(&svg_path, opts.precision)
            } else {
                cached_d.clone()
            };
            let fv = emit_paint(extra_f, xf, &mut defs, &mut def_id, opts.precision, nl);
            let _ = write!(
                body,
                "{ind}<path d=\"{d}\" fill=\"{fv}\" stroke=\"none\"{extra_attrs}/>{nl}"
            );
        }

        // Emit any additional strokes in the Appearance Stack
        for extra_s in strokes.iter().skip(1) {
            let d = if cached_d.is_empty() {
                path_to_svg_d(&svg_path, opts.precision)
            } else {
                cached_d.clone()
            };
            let sp = emit_paint(&extra_s.paint, xf, &mut defs, &mut def_id, opts.precision, nl);
            let sa = format_stroke_attrs(&sp, extra_s, opts.precision);
            let _ = write!(
                body,
                "{ind}<path d=\"{d}\" fill=\"none\"{sa}{extra_attrs}/>{nl}"
            );
        }

        // Emit vector arrowheads for all strokes on open subpaths
        for st in &strokes {
            let col = emit_paint(&st.paint, xf, &mut defs, &mut def_id, opts.precision, nl);
            for sp in &svg_path.subpaths {
                if sp.closed || sp.segments.is_empty() {
                    continue;
                }
                if let (Some(p0), Some(seg0)) = (sp.start(), sp.segments.first()) {
                    if let Some(ah) = build_arrowhead(
                        p0,
                        -seg0.tangent(0.0),
                        st.arrow_start,
                        st.width,
                        st.arrow_scale,
                        false,
                    ) {
                        let ad = path_to_svg_d(&ah, opts.precision);
                        let _ = write!(body, "{ind}<path d=\"{ad}\" fill=\"{col}\" stroke=\"none\"{opacity_attr}/>{nl}");
                    }
                }
                if let (Some(p1), Some(seg1)) = (sp.end(), sp.segments.last()) {
                    if let Some(ah) = build_arrowhead(
                        p1,
                        seg1.tangent(1.0),
                        st.arrow_end,
                        st.width,
                        st.arrow_scale,
                        false,
                    ) {
                        let ad = path_to_svg_d(&ah, opts.precision);
                        let _ = write!(body, "{ind}<path d=\"{ad}\" fill=\"{col}\" stroke=\"none\"{opacity_attr}/>{nl}");
                    }
                }
            }
        }
    }

    // Build <style> block for swatches + CSS classes
    let mut style_block = String::new();
    if opts.include_swatches_css && !doc.swatches.is_empty() {
        style_block.push_str(":root{");
        for (name, col) in &doc.swatches {
            let _ = write!(style_block, "--{name}:{};", col.to_hex());
        }
        style_block.push('}');
    }
    for (cls, decl) in &css_order {
        let _ = write!(style_block, ".{cls}{{{decl}}}");
    }

    let mut out = String::with_capacity(body.len() + defs.len() + style_block.len() + 256);
    if opts.responsive {
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\">{nl}",
            fmt_num(ab.width, opts.precision),
            fmt_num(ab.height, opts.precision),
        );
    } else {
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}{unit}\" height=\"{}{unit}\" viewBox=\"0 0 {} {}\">{nl}",
            fmt_num(ab.width, opts.precision),
            fmt_num(ab.height, opts.precision),
            fmt_num(ab.width, opts.precision),
            fmt_num(ab.height, opts.precision),
        );
    }
    if !style_block.is_empty() {
        let _ = write!(out, "{ind}<style>{style_block}</style>{nl}");
    }
    if !defs.is_empty() {
        let _ = write!(out, "{ind}<defs>{nl}{defs}{ind}</defs>{nl}");
    }
    out.push_str(&body);
    out.push_str("</svg>");
    if !opts.compact {
        out.push('\n');
    }
    out
}

fn emit_paint(
    paint: &Paint,
    xf: clipen_geom::Affine2,
    defs: &mut String,
    def_id: &mut usize,
    prec: usize,
    nl: &str,
) -> String {
    match paint {
        Paint::None => "none".to_owned(),
        Paint::Solid(c) => c.to_hex(),
        Paint::LinearGradient {
            p0,
            p1,
            stops,
            interp,
        } => {
            *def_id += 1;
            let id = format!("lg{}", *def_id);
            let a = xf.apply(*p0);
            let b = xf.apply(*p1);
            let _ = write!(
                defs,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">",
                fmt_num(a.x, prec),
                fmt_num(a.y, prec),
                fmt_num(b.x, prec),
                fmt_num(b.y, prec),
            );
            emit_svg_stops(stops, *interp, defs);
            let _ = write!(defs, "</linearGradient>{nl}");
            format!("url(#{id})")
        }
        Paint::RadialGradient {
            center,
            radius,
            focal,
            stops,
            interp,
        } => {
            *def_id += 1;
            let id = format!("rg{}", *def_id);
            let c = xf.apply(*center);
            let f_attr = if let Some(fp) = focal {
                let f = xf.apply(*fp);
                format!(" fx=\"{}\" fy=\"{}\"", fmt_num(f.x, prec), fmt_num(f.y, prec))
            } else {
                String::new()
            };
            let _ = write!(
                defs,
                "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"{}\" cy=\"{}\" r=\"{}\"{f_attr}>",
                fmt_num(c.x, prec),
                fmt_num(c.y, prec),
                fmt_num(*radius, prec),
            );
            emit_svg_stops(stops, *interp, defs);
            let _ = write!(defs, "</radialGradient>{nl}");
            format!("url(#{id})")
        }
        Paint::FreeformGradient { points } => {
            // SVG fallback: smooth linear/radial approximation across first & last freeform nodes
            if points.len() >= 2 {
                let p0 = points[0];
                let p1 = points[points.len() - 1];
                let approx = Paint::LinearGradient {
                    p0: p0.pos,
                    p1: p1.pos,
                    stops: vec![
                        GradientStop::new(0.0, p0.color),
                        GradientStop::new(1.0, p1.color),
                    ],
                    interp: GradientInterp::Perceptual,
                };
                emit_paint(&approx, xf, defs, def_id, prec, nl)
            } else if let Some(p) = points.first() {
                p.color.to_hex()
            } else {
                "none".to_owned()
            }
        }
    }
}

fn emit_svg_stops(stops: &[GradientStop], interp: GradientInterp, defs: &mut String) {
    if interp == GradientInterp::Perceptual && stops.len() >= 2 {
        // Resample OKLab perceptual ramp into 7 smooth SVG stops so browsers display zero muddy gray!
        for i in 0..=6 {
            let t = f64::from(i) / 6.0;
            let sample_paint = Paint::LinearGradient {
                p0: clipen_geom::Vec2::ZERO,
                p1: clipen_geom::Vec2::X,
                stops: stops.to_vec(),
                interp,
            };
            let col = sample_paint.sample_at(clipen_geom::Vec2::new(t, 0.0));
            let _ = write!(
                defs,
                "<stop offset=\"{}%\" stop-color=\"{}\"/>",
                fmt_num(t * 100.0, 1),
                col.to_hex()
            );
        }
    } else {
        for st in stops {
            let _ = write!(
                defs,
                "<stop offset=\"{}%\" stop-color=\"{}\"/>",
                fmt_num(st.offset * 100.0, 2),
                st.color.to_hex()
            );
        }
    }
}

fn format_stroke_attrs(color: &str, st: &StrokeStyle, prec: usize) -> String {
    let mut s = format!(" stroke=\"{color}\" stroke-width=\"{}\"", fmt_num(st.width, prec));
    let cap = match st.cap {
        clipen_topo::CapStyle::Butt => "butt",
        clipen_topo::CapStyle::Round => "round",
        clipen_topo::CapStyle::Square => "square",
    };
    let join = match st.join {
        clipen_topo::JoinStyle::Sharp => "miter",
        clipen_topo::JoinStyle::Round => "round",
        clipen_topo::JoinStyle::Bevel => "bevel",
    };
    let _ = write!(s, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"");
    if !st.dash.is_empty() {
        let vals: Vec<String> = st.dash.iter().map(|&v| fmt_num(v, prec)).collect();
        let _ = write!(s, " stroke-dasharray=\"{}\"", vals.join(","));
    }
    s
}

/// Convert a [`Path2D`] into a compact SVG `d` path string.
pub fn path_to_svg_d(path: &Path2D, prec: usize) -> String {
    let mut d = String::with_capacity(path.segment_count() * 24);
    for sp in &path.subpaths {
        append_subpath_d(sp, prec, &mut d);
    }
    d
}

fn append_subpath_d(sp: &Subpath, prec: usize, out: &mut String) {
    let Some(start) = sp.start() else {
        return;
    };
    let _ = write!(out, "M{} {}", fmt_num(start.x, prec), fmt_num(start.y, prec));
    let mut last_cmd = 'M';
    for seg in &sp.segments {
        match seg {
            Segment::Line(l) => {
                if last_cmd == 'L' {
                    out.push(' ');
                } else {
                    out.push('L');
                    last_cmd = 'L';
                }
                let _ = write!(out, "{} {}", fmt_num(l.p1.x, prec), fmt_num(l.p1.y, prec));
            }
            Segment::Quad(q) => {
                if last_cmd == 'Q' {
                    out.push(' ');
                } else {
                    out.push('Q');
                    last_cmd = 'Q';
                }
                let _ = write!(
                    out,
                    "{} {} {} {}",
                    fmt_num(q.p1.x, prec),
                    fmt_num(q.p1.y, prec),
                    fmt_num(q.p2.x, prec),
                    fmt_num(q.p2.y, prec)
                );
            }
            Segment::Cubic(c) => {
                if last_cmd == 'C' {
                    out.push(' ');
                } else {
                    out.push('C');
                    last_cmd = 'C';
                }
                let _ = write!(
                    out,
                    "{} {} {} {} {} {}",
                    fmt_num(c.p1.x, prec),
                    fmt_num(c.p1.y, prec),
                    fmt_num(c.p2.x, prec),
                    fmt_num(c.p2.y, prec),
                    fmt_num(c.p3.x, prec),
                    fmt_num(c.p3.y, prec)
                );
            }
            Segment::Conic(_) | Segment::Nurbs(_) => {
                for c in seg.to_cubics(DEFAULT_CUBIC_TOL) {
                    if last_cmd == 'C' {
                        out.push(' ');
                    } else {
                        out.push('C');
                        last_cmd = 'C';
                    }
                    let _ = write!(
                        out,
                        "{} {} {} {} {} {}",
                        fmt_num(c.p1.x, prec),
                        fmt_num(c.p1.y, prec),
                        fmt_num(c.p2.x, prec),
                        fmt_num(c.p2.y, prec),
                        fmt_num(c.p3.x, prec),
                        fmt_num(c.p3.y, prec)
                    );
                }
            }
        }
    }
    if sp.closed {
        out.push('Z');
    }
}

pub fn fmt_num(v: f64, prec: usize) -> String {
    let v = if v.abs() < 1e-9 { 0.0 } else { v };
    let s = format!("{v:.prec$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" || trimmed.is_empty() {
            "0".to_owned()
        } else {
            trimmed.to_owned()
        }
    } else {
        s
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
