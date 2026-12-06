//! Pure-Rust native vector PDF 1.7 exporter with exact cubic Beziers, RGB fill/stroke,
//! physical unit scaling (`px`/`mm`/`pt`/`in`), bleed MediaBox/TrimBox, and crop marks.

use std::fmt::Write as _;

use clipen_geom::{path::DEFAULT_CUBIC_TOL, Affine2, Segment};
use clipen_scene::{Document, FillRule};

/// PDF export options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PdfOptions {
    pub crop_marks: bool,
}

/// Export a [`Document`] to raw PDF 1.7 bytes.
pub fn export_pdf(doc: &Document, opts: PdfOptions) -> Vec<u8> {
    let ab = &doc.artboard;
    let pt_scale = ab.units.to_pt();
    let bleed_pt = ab.bleed * pt_scale;
    let w_pt = ab.width * pt_scale;
    let h_pt = ab.height * pt_scale;
    let media_w = w_pt + 2.0 * bleed_pt;
    let media_h = h_pt + 2.0 * bleed_pt;

    // Document coords -> SVG Y-down -> PDF Y-up in points (shifted by bleed)
    let to_svg = ab.to_svg_transform();
    let svg_to_pdf = Affine2::translate(bleed_pt, h_pt + bleed_pt)
        .then(Affine2::scale(pt_scale, -pt_scale));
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
        let has_fill = !shape.fill.is_none();
        let has_stroke = shape
            .stroke
            .as_ref()
            .is_some_and(|st| !st.paint.is_none() && st.width > 0.0);
        if !has_fill && !has_stroke {
            continue;
        }

        stream.push_str("q\n");
        if has_fill {
            let c = shape.fill.sample_at(shape.path.bbox().center());
            let _ = writeln!(stream, "{:.4} {:.4} {:.4} rg", c.r, c.g, c.b);
        }
        if let Some(st) = &shape.stroke {
            if has_stroke {
                let c = st.paint.sample_at(shape.path.bbox().center());
                let _ = writeln!(stream, "{:.4} {:.4} {:.4} RG", c.r, c.g, c.b);
                let _ = writeln!(stream, "{:.4} w", st.width * pt_scale);
                let cap = match st.cap {
                    clipen_topo::CapStyle::Butt => 0,
                    clipen_topo::CapStyle::Round => 1,
                    clipen_topo::CapStyle::Square => 2,
                };
                let join = match st.join {
                    clipen_topo::JoinStyle::Sharp => 0,
                    clipen_topo::JoinStyle::Round => 1,
                    clipen_topo::JoinStyle::Bevel => 2,
                };
                let _ = writeln!(stream, "{cap} J {join} j");
                if !st.dash.is_empty() {
                    let ds: Vec<String> = st
                        .dash
                        .iter()
                        .map(|&v| format!("{:.3}", v * pt_scale))
                        .collect();
                    let _ = writeln!(stream, "[{}] 0 d", ds.join(" "));
                }
            }
        }

        for sp in &pdf_path.subpaths {
            let Some(start) = sp.start() else {
                continue;
            };
            let _ = writeln!(stream, "{:.3} {:.3} m", start.x, start.y);
            for seg in &sp.segments {
                match seg {
                    Segment::Line(l) => {
                        let _ = writeln!(stream, "{:.3} {:.3} l", l.p1.x, l.p1.y);
                    }
                    _ => {
                        for c in seg.to_cubics(DEFAULT_CUBIC_TOL) {
                            let _ = writeln!(
                                stream,
                                "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
                                c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y
                            );
                        }
                    }
                }
            }
            if sp.closed {
                stream.push_str("h\n");
            }
        }

        let op = match (has_fill, has_stroke, shape.fill_rule) {
            (true, true, FillRule::NonZero) => "B",
            (true, true, FillRule::EvenOdd) => "B*",
            (true, false, FillRule::NonZero) => "f",
            (true, false, FillRule::EvenOdd) => "f*",
            (false, true, _) => "S",
            (false, false, _) => "n",
        };
        let _ = writeln!(stream, "{op}\nQ");
    }

    if opts.crop_marks && bleed_pt > 0.5 {
        let len = (bleed_pt * 0.7).max(4.0);
        let _ = writeln!(stream, "q 0 0 0 RG 0.25 w");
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
        stream.push_str("Q\n");
    }

    // Assemble minimal standards-compliant PDF 1.7 file with exact xref byte offsets
    let mut pdf = Vec::with_capacity(stream.len() + 1024);
    pdf.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = vec![0usize];
    let objects: Vec<String> = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_owned(),
        format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {media_w:.3} {media_h:.3}] /TrimBox [{bleed_pt:.3} {bleed_pt:.3} {:.3} {:.3}] /Contents 4 0 R /Resources << >> >>\nendobj\n",
            bleed_pt + w_pt,
            bleed_pt + h_pt
        ),
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
            stream.len()
        ),
    ];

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
