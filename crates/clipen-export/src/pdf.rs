//! Pure-Rust native vector PDF 1.7 exporter with exact cubic Beziers, native `/ShadingType 2`
//! (axial) & `/ShadingType 3` (radial) vector gradients, multi-fill/multi-stroke Appearance Stacks,
//! arrowheads, multi-artboard multi-page support, bleed MediaBox/TrimBox, and crop marks.

use std::fmt::Write as _;

use clipen_geom::{path::DEFAULT_CUBIC_TOL, Affine2, Path2D, Segment};
use clipen_scene::{Artboard, Document, FillRule};
use clipen_topo::{build_arrowhead, CapStyle, JoinStyle};

use crate::pdf_shading::ShadingTable;

/// PDF export options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PdfOptions {
    pub crop_marks: bool,
}

/// Export a [`Document`] (single or multi-artboard) to raw PDF 1.7 bytes.
pub fn export_pdf(doc: &Document, opts: PdfOptions) -> Vec<u8> {
    let artboards = doc.all_artboards();
    let mut shadings = ShadingTable::default();
    let mut page_streams: Vec<(f64, f64, f64, f64, f64, String)> = Vec::with_capacity(artboards.len());

    for ab in &artboards {
        let (media_w, media_h, bleed_pt, w_pt, h_pt, stream) =
            build_pdf_page_stream(doc, ab, opts, &mut shadings);
        page_streams.push((media_w, media_h, bleed_pt, w_pt, h_pt, stream));
    }

    // Object numbering:
    // 1: Catalog
    // 2: Pages
    // For each page p in 0..P:
    //   page_obj = 3 + 2*p
    //   content_obj = 4 + 2*p
    // Shaders start at 3 + 2*P
    let n_pages = page_streams.len();
    let sh_base = 3 + 2 * n_pages;
    let mut sh_res = String::new();
    for (idx, (name, _)) in shadings.entries.iter().enumerate() {
        let _ = write!(sh_res, "/{name} {} 0 R ", sh_base + idx);
    }
    let shading_dict = if sh_res.is_empty() {
        String::new()
    } else {
        format!("/Shading << {sh_res}>> ")
    };

    let kids: Vec<String> = (0..n_pages).map(|p| format!("{} 0 R", 3 + 2 * p)).collect();
    let mut objects: Vec<String> = Vec::with_capacity(sh_base + shadings.entries.len());
    objects.push("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned());
    objects.push(format!(
        "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
        kids.join(" "),
        n_pages
    ));

    for (p, (media_w, media_h, bleed_pt, w_pt, h_pt, stream)) in page_streams.into_iter().enumerate()
    {
        let page_id = 3 + 2 * p;
        let cont_id = 4 + 2 * p;
        objects.push(format!(
            "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {media_w:.3} {media_h:.3}] /TrimBox [{bleed_pt:.3} {bleed_pt:.3} {:.3} {:.3}] /BleedBox [0 0 {media_w:.3} {media_h:.3}] /Contents {cont_id} 0 R /Resources << {shading_dict}>> >>\nendobj\n",
            bleed_pt + w_pt,
            bleed_pt + h_pt
        ));
        objects.push(format!(
            "{cont_id} 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
            stream.len()
        ));
    }

    for (idx, (_, dict)) in shadings.entries.iter().enumerate() {
        let id = sh_base + idx;
        objects.push(format!("{id} 0 obj\n{dict}\nendobj\n"));
    }

    let mut pdf = Vec::with_capacity(4096);
    pdf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize];
    for obj in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj.as_bytes());
    }

    let xref_pos = pdf.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len());
    for &off in offsets.iter().skip(1) {
        let _ = writeln!(xref, "{off:010} 00000 n ");
    }
    let _ = write!(
        xref,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
        offsets.len()
    );
    pdf.extend_from_slice(xref.as_bytes());
    pdf
}

fn build_pdf_page_stream(
    doc: &Document,
    ab: &Artboard,
    opts: PdfOptions,
    shadings: &mut ShadingTable,
) -> (f64, f64, f64, f64, f64, String) {
    let pt_scale = ab.units.to_pt();
    let bleed_pt = ab.bleed * pt_scale;
    let w_pt = ab.width * pt_scale;
    let h_pt = ab.height * pt_scale;
    let media_w = w_pt + 2.0 * bleed_pt;
    let media_h = h_pt + 2.0 * bleed_pt;

    let to_svg = ab.to_svg_transform();
    let svg_to_pdf =
        Affine2::translate(bleed_pt, h_pt + bleed_pt).then(Affine2::scale(pt_scale, -pt_scale));
    let xf = svg_to_pdf.then(to_svg);

    let mut stream = String::with_capacity(4096);
    if let Some(bg) = ab.background {
        let _ = writeln!(
            stream,
            "q {:.4} {:.4} {:.4} rg 0 0 {:.3} {:.3} re f Q",
            bg.r, bg.g, bg.b, media_w, media_h
        );
    }

    for shape in &doc.shapes {
        if !shape.visible || shape.path.is_empty() {
            continue;
        }
        let pdf_path = shape.path.transform(xf);

        // Emit fills (native PDF vector shading for gradients, RGB for solids)
        for fill in shape.all_fills() {
            stream.push_str("q\n");
            if let Some(clip) = &shape.clip_path {
                emit_pdf_path(&clip.transform(xf), &mut stream);
                stream.push_str("W n\n");
            }
            if let Some(sh_name) = shadings.register(fill, xf) {
                emit_pdf_path(&pdf_path, &mut stream);
                let clip_op = match shape.fill_rule {
                    FillRule::NonZero => "W n",
                    FillRule::EvenOdd => "W* n",
                };
                let _ = writeln!(stream, "{clip_op} /{sh_name} sh Q");
            } else {
                let c = fill.sample_at(shape.path.bbox().center());
                let _ = writeln!(stream, "{:.4} {:.4} {:.4} rg", c.r, c.g, c.b);
                emit_pdf_path(&pdf_path, &mut stream);
                let op = match shape.fill_rule {
                    FillRule::NonZero => "f",
                    FillRule::EvenOdd => "f*",
                };
                let _ = writeln!(stream, "{op} Q");
            }
        }

        // Emit strokes + arrowheads
        for st in shape.all_strokes() {
            let c = st.paint.sample_at(shape.path.bbox().center());
            let sw = st.width * pt_scale;
            let cap = match st.cap {
                CapStyle::Butt => 0,
                CapStyle::Round => 1,
                CapStyle::Square => 2,
            };
            let join = match st.join {
                JoinStyle::Sharp => 0,
                JoinStyle::Round => 1,
                JoinStyle::Bevel => 2,
            };
            stream.push_str("q\n");
            if let Some(clip) = &shape.clip_path {
                emit_pdf_path(&clip.transform(xf), &mut stream);
                stream.push_str("W n\n");
            }
            let _ = writeln!(
                stream,
                "{:.4} {:.4} {:.4} RG {:.4} w {cap} J {join} j",
                c.r, c.g, c.b, sw
            );
            if !st.dash.is_empty() {
                let ds: Vec<String> = st
                    .dash
                    .iter()
                    .map(|&v| format!("{:.3}", v * pt_scale))
                    .collect();
                let _ = writeln!(stream, "[{}] 0 d", ds.join(" "));
            }
            emit_pdf_path(&pdf_path, &mut stream);
            stream.push_str("S Q\n");

            for sp in &pdf_path.subpaths {
                if sp.closed || sp.segments.is_empty() {
                    continue;
                }
                if let (Some(p0), Some(seg0)) = (sp.start(), sp.segments.first()) {
                    if let Some(ah) =
                        build_arrowhead(p0, -seg0.tangent(0.0), st.arrow_start, sw, st.arrow_scale, false)
                    {
                        let _ = writeln!(stream, "q {:.4} {:.4} {:.4} rg", c.r, c.g, c.b);
                        emit_pdf_path(&ah, &mut stream);
                        stream.push_str("f Q\n");
                    }
                }
                if let (Some(p1), Some(seg1)) = (sp.end(), sp.segments.last()) {
                    if let Some(ah) =
                        build_arrowhead(p1, seg1.tangent(1.0), st.arrow_end, sw, st.arrow_scale, false)
                    {
                        let _ = writeln!(stream, "q {:.4} {:.4} {:.4} rg", c.r, c.g, c.b);
                        emit_pdf_path(&ah, &mut stream);
                        stream.push_str("f Q\n");
                    }
                }
            }
        }
    }

    if opts.crop_marks && bleed_pt > 0.5 {
        emit_prepress_marks(bleed_pt, w_pt, h_pt, &mut stream);
    }

    (media_w, media_h, bleed_pt, w_pt, h_pt, stream)
}

/// Emit press-ready CMYK registration crop marks, 4 crosshair registration targets,
/// and a CMYK process color control strip inside the page bleed margin.
pub(crate) fn emit_prepress_marks(bleed_pt: f64, w_pt: f64, h_pt: f64, stream: &mut String) {
    let len = (bleed_pt * 0.7).max(4.0);
    // Registration black (100% C/M/Y/K) corner crop marks
    let _ = writeln!(stream, "q 1 1 1 1 K 0.25 w");
    for &(x, y, dx, dy) in &[
        (bleed_pt, bleed_pt, -len, 0.0),
        (bleed_pt, bleed_pt, 0.0, -len),
        (bleed_pt + w_pt, bleed_pt, len, 0.0),
        (bleed_pt + w_pt, bleed_pt, 0.0, -len),
        (bleed_pt, bleed_pt + h_pt, -len, 0.0),
        (bleed_pt, bleed_pt + h_pt, 0.0, len),
        (bleed_pt + w_pt, bleed_pt + h_pt, len, 0.0),
        (bleed_pt + w_pt, bleed_pt + h_pt, 0.0, len),
    ] {
        let _ = writeln!(stream, "{x:.3} {y:.3} m {:.3} {:.3} l S", x + dx, y + dy);
    }

    // Four circular crosshair registration targets centered along each bleed edge
    let r = (bleed_pt * 0.30).clamp(1.8, 3.5);
    let k = r * 0.552_284_75;
    let arm = r * 1.65;
    let cx = bleed_pt + w_pt * 0.5;
    let cy = bleed_pt + h_pt * 0.5;
    for &(tx, ty) in &[
        (cx, bleed_pt * 0.5),
        (cx, bleed_pt + h_pt + bleed_pt * 0.5),
        (bleed_pt * 0.5, cy),
        (bleed_pt + w_pt + bleed_pt * 0.5, cy),
    ] {
        let _ = writeln!(
            stream,
            "{:.3} {:.3} m {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c S",
            tx + r, ty,
            tx + r, ty + k, tx + k, ty + r, tx, ty + r,
            tx - k, ty + r, tx - r, ty + k, tx - r, ty,
            tx - r, ty - k, tx - k, ty - r, tx, ty - r,
            tx + k, ty - r, tx + r, ty - k, tx + r, ty
        );
        let _ = writeln!(
            stream,
            "{:.3} {:.3} m {:.3} {:.3} l {:.3} {:.3} m {:.3} {:.3} l S",
            tx - arm, ty, tx + arm, ty, tx, ty - arm, tx, ty + arm
        );
    }

    // CMYK process color bar (C, M, Y, K, 50% K) tucked into top-left bleed margin
    let sw = (bleed_pt * 0.55).clamp(2.5, 6.0);
    let bar_y = bleed_pt + h_pt + (bleed_pt - sw) * 0.5;
    let bar_x0 = bleed_pt + 6.0;
    for (idx, &(c, m, y, blk)) in [
        (1.0, 0.0, 0.0, 0.0),
        (0.0, 1.0, 0.0, 0.0),
        (0.0, 0.0, 1.0, 0.0),
        (0.0, 0.0, 0.0, 1.0),
        (0.0, 0.0, 0.0, 0.5),
    ]
    .iter()
    .enumerate()
    {
        let bx = bar_x0 + (idx as f64) * (sw + 1.0);
        let _ = writeln!(
            stream,
            "{c:.2} {m:.2} {y:.2} {blk:.2} k {bx:.3} {bar_y:.3} {sw:.3} {sw:.3} re f"
        );
    }
    stream.push_str("Q\n");
}

fn emit_pdf_path(path: &Path2D, out: &mut String) {
    for sp in &path.subpaths {
        let Some(start) = sp.start() else { continue };
        let _ = writeln!(out, "{:.3} {:.3} m", start.x, start.y);
        for seg in &sp.segments {
            match seg {
                Segment::Line(l) => {
                    let _ = writeln!(out, "{:.3} {:.3} l", l.p1.x, l.p1.y);
                }
                _ => {
                    for c in seg.to_cubics(DEFAULT_CUBIC_TOL) {
                        let _ = writeln!(
                            out,
                            "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
                            c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y
                        );
                    }
                }
            }
        }
        if sp.closed {
            out.push_str("h\n");
        }
    }
}
