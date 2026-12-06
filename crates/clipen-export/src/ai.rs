//! Native Adobe Illustrator `.ai` Exporter (Modern PDF-compatible `.ai` with `/OCG` layers,
//! `/ExtGState` 16 blend modes & opacity, and XMP metadata; plus Classic AI8 PostScript `.ai`)
//! and pure-Rust `.ai` Importer (supporting both compressed modern `.ai` and classic AI8 `.ai`).

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use clipen_geom::{
    path::DEFAULT_CUBIC_TOL, Affine2, CubicBez, LineSeg, Path2D, Segment, Subpath, Vec2,
};
use clipen_scene::{
    Artboard, Color, CoordSystem, Document, FillRule, GradientInterp, GradientStop, OriginMode,
    Paint, Shape, StrokeStyle, Units,
};
use clipen_topo::{build_arrowhead, CapStyle, JoinStyle};

use crate::inflate::inflate_zlib;
use crate::pdf_shading::ShadingTable;

/// Options for `.ai` export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AiOptions {
    pub crop_marks: bool,
}

/// Errors when importing an `.ai` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiImportError {
    UnrecognizedFormat,
    DecompressFailed(&'static str),
}

impl fmt::Display for AiImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnrecognizedFormat => f.write_str("unrecognized .ai file (expected PDF-compatible .ai or AI8 PostScript)"),
            Self::DecompressFailed(msg) => write!(f, "failed decompressing .ai FlateDecode stream: {msg}"),
        }
    }
}

impl std::error::Error for AiImportError {}

/// Export a [`Document`] (single or multi-artboard) as a modern PDF-compatible Adobe Illustrator
/// `.ai` file with Illustrator XMP metadata, named `/OCG` layers, `/ExtGState` 16 blend modes &
/// alpha, native `/ShadingType 2` & `/ShadingType 3` vector gradients, multi-fill/multi-stroke
/// appearance stacks, arrowheads, and exact cubic Beziers.
pub fn export_ai(doc: &Document, opts: AiOptions) -> Vec<u8> {
    let artboards = doc.all_artboards();

    // Collect distinct layers for PDF /OCG Optional Content Groups
    let mut layer_order: Vec<String> = Vec::new();
    let mut layer_ids: BTreeMap<String, usize> = BTreeMap::new();
    for shape in &doc.shapes {
        if !shape.visible || shape.path.is_empty() {
            continue;
        }
        let lname = if shape.layer.is_empty() {
            "Layer 1".to_owned()
        } else {
            shape.layer.clone()
        };
        if !layer_ids.contains_key(&lname) {
            let id = layer_order.len();
            layer_ids.insert(lname.clone(), id);
            layer_order.push(lname);
        }
    }
    if layer_order.is_empty() {
        layer_ids.insert("Layer 1".to_owned(), 0);
        layer_order.push("Layer 1".to_owned());
    }

    // Collect distinct (opacity_q, blend_mode) ExtGStates and vector shadings across all artboards
    let mut gs_map: BTreeMap<(u16, &'static str), usize> = BTreeMap::new();
    let mut gs_list: Vec<(f64, &'static str)> = Vec::new();
    let mut shadings = ShadingTable::default();
    let mut page_entries: Vec<(f64, f64, f64, f64, f64, String)> =
        Vec::with_capacity(artboards.len());

    for ab in &artboards {
        let pt_scale = ab.units.to_pt();
        let bleed_pt = ab.bleed * pt_scale;
        let w_pt = ab.width * pt_scale;
        let h_pt = ab.height * pt_scale;
        let media_w = w_pt + 2.0 * bleed_pt;
        let media_h = h_pt + 2.0 * bleed_pt;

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

        for (layer_idx, layer_name) in layer_order.iter().enumerate() {
            let _ = writeln!(stream, "/OC /L{layer_idx} BDC");
            for shape in &doc.shapes {
                if !shape.visible || shape.path.is_empty() {
                    continue;
                }
                let sl = if shape.layer.is_empty() {
                    "Layer 1"
                } else {
                    &shape.layer
                };
                if sl != layer_name {
                    continue;
                }

                let ai_path = shape.path.transform(xf);
                let q = (shape.opacity.clamp(0.0, 1.0) * 1000.0).round() as u16;
                let bm = shape.blend_mode.as_pdf();
                let gs_id = if let Some(&id) = gs_map.get(&(q, bm)) {
                    id
                } else {
                    let id = gs_list.len();
                    gs_list.push((f64::from(q) / 1000.0, bm));
                    gs_map.insert((q, bm), id);
                    id
                };

                // Emit each fill in the Appearance Stack (vector /Shading for gradients!)
                for fill in shape.all_fills() {
                    let _ = writeln!(stream, "q /GS{gs_id} gs");
                    if let Some(clip) = &shape.clip_path {
                        emit_pdf_path(&clip.transform(xf), &mut stream);
                        stream.push_str("W n\n");
                    }
                    if let Some(sh_name) = shadings.register(fill, xf) {
                        emit_pdf_path(&ai_path, &mut stream);
                        let clip_op = match shape.fill_rule {
                            FillRule::NonZero => "W n",
                            FillRule::EvenOdd => "W* n",
                        };
                        let _ = writeln!(stream, "{clip_op} /{sh_name} sh Q");
                    } else {
                        let c = fill.sample_at(shape.path.bbox().center());
                        let _ = writeln!(stream, "{:.4} {:.4} {:.4} rg", c.r, c.g, c.b);
                        emit_pdf_path(&ai_path, &mut stream);
                        let op = match shape.fill_rule {
                            FillRule::NonZero => "f",
                            FillRule::EvenOdd => "f*",
                        };
                        let _ = writeln!(stream, "{op} Q");
                    }
                }

                // Emit each stroke + arrowheads in the Appearance Stack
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
                    let _ = writeln!(stream, "q /GS{gs_id} gs");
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
                    emit_pdf_path(&ai_path, &mut stream);
                    stream.push_str("S Q\n");

                    for sp in &ai_path.subpaths {
                        if sp.closed || sp.segments.is_empty() {
                            continue;
                        }
                        if let (Some(p0), Some(seg0)) = (sp.start(), sp.segments.first()) {
                            if let Some(ah) = build_arrowhead(
                                p0,
                                -seg0.tangent(0.0),
                                st.arrow_start,
                                sw,
                                st.arrow_scale,
                                false,
                            ) {
                                let _ = writeln!(
                                    stream,
                                    "q /GS{gs_id} gs {:.4} {:.4} {:.4} rg",
                                    c.r, c.g, c.b
                                );
                                emit_pdf_path(&ah, &mut stream);
                                stream.push_str("f Q\n");
                            }
                        }
                        if let (Some(p1), Some(seg1)) = (sp.end(), sp.segments.last()) {
                            if let Some(ah) = build_arrowhead(
                                p1,
                                seg1.tangent(1.0),
                                st.arrow_end,
                                sw,
                                st.arrow_scale,
                                false,
                            ) {
                                let _ = writeln!(
                                    stream,
                                    "q /GS{gs_id} gs {:.4} {:.4} {:.4} rg",
                                    c.r, c.g, c.b
                                );
                                emit_pdf_path(&ah, &mut stream);
                                stream.push_str("f Q\n");
                            }
                        }
                    }
                }
            }
            stream.push_str("EMC\n");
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

        page_entries.push((media_w, media_h, bleed_pt, w_pt, h_pt, stream));
    }

    // Build XMP Adobe Illustrator metadata packet
    let xmp = "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n\
         <dc:format>application/vnd.adobe.illustrator</dc:format>\n\
         <xmp:CreatorTool>Clipen 0.4</xmp:CreatorTool>\n\
         </rdf:Description>\n\
         </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"w\"?>\n";

    // Object layout:
    // 1: Catalog
    // 2: XMP Metadata
    // 3: Pages
    // 4..(4 + 2*P): (Page, Content) pairs
    // ocg_base..(ocg_base + L): OCG layers
    // gs_base..(gs_base + G): ExtGStates
    // sh_base..(sh_base + S): Shading dictionaries
    let n_pages = page_entries.len();
    let ocg_base = 4 + 2 * n_pages;
    let gs_base = ocg_base + layer_order.len();
    let sh_base = gs_base + gs_list.len();

    let mut ocg_refs = Vec::with_capacity(layer_order.len());
    let mut ocg_props = String::new();
    for i in 0..layer_order.len() {
        let obj_id = ocg_base + i;
        ocg_refs.push(format!("{obj_id} 0 R"));
        let _ = write!(ocg_props, "/L{i} {obj_id} 0 R ");
    }

    let mut gs_res = String::new();
    for i in 0..gs_list.len() {
        let obj_id = gs_base + i;
        let _ = write!(gs_res, "/GS{i} {obj_id} 0 R ");
    }

    let mut sh_res = String::new();
    for (i, (name, _)) in shadings.entries.iter().enumerate() {
        let obj_id = sh_base + i;
        let _ = write!(sh_res, "/{name} {obj_id} 0 R ");
    }
    let sh_dict = if sh_res.is_empty() {
        String::new()
    } else {
        format!(" /Shading << {sh_res}>>")
    };

    let kids: Vec<String> = (0..n_pages).map(|p| format!("{} 0 R", 4 + 2 * p)).collect();
    let mut objects = Vec::with_capacity(sh_base + shadings.entries.len());
    objects.push(format!(
        "1 0 obj\n<< /Type /Catalog /Metadata 2 0 R /Pages 3 0 R /OCProperties << /OCGs [{}] /D << /ON [{}] /Order [{}] >> >> >>\nendobj\n",
        ocg_refs.join(" "),
        ocg_refs.join(" "),
        ocg_refs.join(" ")
    ));
    objects.push(format!(
        "2 0 obj\n<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{xmp}endstream\nendobj\n",
        xmp.len()
    ));
    objects.push(format!(
        "3 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
        kids.join(" "),
        n_pages
    ));
    for (p, (media_w, media_h, bleed_pt, w_pt, h_pt, stream)) in
        page_entries.into_iter().enumerate()
    {
        let page_id = 4 + 2 * p;
        let cont_id = 5 + 2 * p;
        objects.push(format!(
            "{page_id} 0 obj\n<< /Type /Page /Parent 3 0 R /MediaBox [0 0 {media_w:.3} {media_h:.3}] /TrimBox [{bleed_pt:.3} {bleed_pt:.3} {:.3} {:.3}] /BleedBox [0 0 {media_w:.3} {media_h:.3}] /Contents {cont_id} 0 R /Resources << /Properties << {ocg_props}>> /ExtGState << {gs_res}>>{sh_dict} >> >>\nendobj\n",
            bleed_pt + w_pt,
            bleed_pt + h_pt
        ));
        objects.push(format!(
            "{cont_id} 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
            stream.len()
        ));
    }
    for (i, lname) in layer_order.iter().enumerate() {
        let id = ocg_base + i;
        let escaped = lname.replace('(', "\\(").replace(')', "\\)");
        objects.push(format!(
            "{id} 0 obj\n<< /Type /OCG /Name ({escaped}) >>\nendobj\n"
        ));
    }
    for (i, &(alpha, bm)) in gs_list.iter().enumerate() {
        let id = gs_base + i;
        objects.push(format!(
            "{id} 0 obj\n<< /Type /ExtGState /ca {alpha:.3} /CA {alpha:.3} /BM /{bm} >>\nendobj\n"
        ));
    }
    for (i, (_, dict)) in shadings.entries.iter().enumerate() {
        let id = sh_base + i;
        objects.push(format!("{id} 0 obj\n{dict}\nendobj\n"));
    }

    let mut pdf = Vec::with_capacity(xmp.len() + 4096);
    pdf.extend_from_slice(b"%PDF-1.6\n%\xE2\xE3\xCF\xD3\n");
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

/// Export a [`Document`] as classic Adobe Illustrator 8 PostScript `.ai`
/// (universally imported by MoI3D, Rhino, Cinema 4D, Blender, and Illustrator).
pub fn export_ai8(doc: &Document) -> String {
    let ab = &doc.artboard;
    let pt_scale = ab.units.to_pt();
    let w_pt = ab.width * pt_scale;
    let h_pt = ab.height * pt_scale;

    let to_svg = ab.to_svg_transform();
    let svg_to_ai = Affine2::translate(0.0, h_pt).then(Affine2::scale(pt_scale, -pt_scale));
    let xf = svg_to_ai.then(to_svg);

    let mut out = String::with_capacity(4096);
    let _ = write!(
        out,
        "%!PS-Adobe-3.0\n\
         %%Creator: Adobe Illustrator(R) 8.0\n\
         %%For: (Clipen 0.4)\n\
         %%Title: (clipen_export.ai)\n\
         %%BoundingBox: 0 0 {} {}\n\
         %%HiResBoundingBox: 0.0 0.0 {:.3} {:.3}\n\
         %%EndComments\n\
         %%BeginProlog\n\
         %%EndProlog\n\
         %%BeginSetup\n\
         %%EndSetup\n",
        w_pt.ceil() as i64,
        h_pt.ceil() as i64,
        w_pt,
        h_pt
    );

    let mut layers: BTreeMap<String, Vec<&Shape>> = BTreeMap::new();
    for s in &doc.shapes {
        if s.visible && !s.path.is_empty() {
            let l = if s.layer.is_empty() {
                "Layer 1".to_owned()
            } else {
                s.layer.clone()
            };
            layers.entry(l).or_default().push(s);
        }
    }

    for (lname, shapes) in layers {
        let _ = writeln!(out, "%AI5_BeginLayer\n1 1 1 1 0 0 0 79 128 255 Lb\n({lname}) Ln");
        for shape in shapes {
            let path = shape.path.transform(xf);
            let fill_c = shape.all_fills().next().map(|f| f.sample_at(shape.path.bbox().center()));
            let stroke_st = shape.all_strokes().next();

            if let Some(fc) = fill_c {
                let _ = writeln!(out, "{:.4} {:.4} {:.4} Xa", fc.r, fc.g, fc.b);
            }
            if let Some(st) = stroke_st {
                let sc = st.paint.sample_at(shape.path.bbox().center());
                let _ = writeln!(
                    out,
                    "{:.4} {:.4} {:.4} XA\n{:.4} w",
                    sc.r,
                    sc.g,
                    sc.b,
                    st.width * pt_scale
                );
            }
            let paint_op = match (fill_c.is_some(), stroke_st.is_some()) {
                (true, true) => "b",
                (true, false) => "f",
                (false, true) => "S",
                (false, false) => "N",
            };
            let multi = path.subpaths.len() > 1;
            if multi {
                out.push_str("*u\n");
            }
            for sp in &path.subpaths {
                let Some(start) = sp.start() else {
                    continue;
                };
                let _ = writeln!(out, "{:.3} {:.3} m", start.x, start.y);
                for seg in &sp.segments {
                    match seg {
                        Segment::Line(l) => {
                            let _ = writeln!(out, "{:.3} {:.3} L", l.p1.x, l.p1.y);
                        }
                        _ => {
                            for c in seg.to_cubics(DEFAULT_CUBIC_TOL) {
                                let _ = writeln!(
                                    out,
                                    "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} C",
                                    c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y
                                );
                            }
                        }
                    }
                }
                let op = if sp.closed {
                    paint_op
                } else if stroke_st.is_some() {
                    "S"
                } else {
                    "F"
                };
                let _ = writeln!(out, "{op}");
            }
            if multi {
                out.push_str("*U\n");
            }
        }
        out.push_str("LB\n%AI5_EndLayer--\n");
    }

    out.push_str("%%PageTrailer\n%%Trailer\n%%EOF\n");
    out
}

/// Pure-Rust `.ai` importer supporting BOTH modern PDF-compatible `.ai` (including `/FlateDecode`
/// compressed streams!) and classic Illustrator 8 PostScript `.ai`.
pub fn import_ai(bytes: &[u8]) -> Result<Document, AiImportError> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(64)]);
    if head.contains("%PDF-") {
        Ok(import_pdf_ai(bytes))
    } else if head.contains("%!PS-Adobe") || head.contains("%%Creator: Adobe Illustrator") {
        let text = String::from_utf8_lossy(bytes);
        Ok(parse_ai_ps_stream(&text, None, &BTreeMap::new()))
    } else {
        Err(AiImportError::UnrecognizedFormat)
    }
}

fn import_pdf_ai(bytes: &[u8]) -> Document {
    // Extract MediaBox [x0 y0 x1 y1] directly from raw bytes (zero UTF-8 char-boundary assumptions)
    let media_box = extract_pdf_mediabox_bytes(bytes);

    // Index PDF /Shading dictionaries (/Sh1 -> Paint) and /XObject Form bindings (/Fm0 -> obj_id)
    let shadings = extract_pdf_shadings(bytes);
    let xobject_refs = extract_pdf_resource_map(bytes, b"/XObject");

    // Extract and decode PDF vector content streams (both plain and /FlateDecode),
    // separating Form XObjects by object number so `/FmN Do` expands under its /Matrix & CTM.
    let mut form_streams: BTreeMap<usize, (Option<String>, String)> = BTreeMap::new();
    let mut page_ops = String::new();
    let mut cursor = 0usize;
    while let Some(pos) = find_bytes(&bytes[cursor..], b"stream") {
        let s_pos = cursor + pos;
        let preceded_by_end = s_pos >= 3 && &bytes[s_pos - 3..s_pos] == b"end";
        let followed_by_eol = matches!(bytes.get(s_pos + 6), Some(b'\r' | b'\n'));
        if preceded_by_end || !followed_by_eol {
            cursor = s_pos + 6;
            continue;
        }
        let dict_start = s_pos.saturating_sub(512);
        let dict_slice = String::from_utf8_lossy(&bytes[dict_start..s_pos]);
        let skip_stream = dict_slice.contains("/Subtype /XML")
            || dict_slice.contains("/Subtype/XML")
            || dict_slice.contains("/Subtype /Image")
            || dict_slice.contains("/Subtype/Image")
            || dict_slice.contains("/Length1");
        let is_form =
            dict_slice.contains("/Subtype /Form") || dict_slice.contains("/Subtype/Form");
        let is_flate = dict_slice.contains("/FlateDecode");
        let obj_id = extract_last_obj_id(&dict_slice);
        let form_matrix = if is_form {
            extract_pdf_array_str(&dict_slice, "/Matrix")
        } else {
            None
        };

        let mut data_start = s_pos + 6;
        if bytes.get(data_start) == Some(&b'\r') {
            data_start += 1;
        }
        if bytes.get(data_start) == Some(&b'\n') {
            data_start += 1;
        }
        let Some(end_rel) = find_bytes(&bytes[data_start..], b"endstream") else {
            break;
        };
        let mut data_end = data_start + end_rel;
        while data_end > data_start && matches!(bytes[data_end - 1], b'\n' | b'\r') {
            data_end -= 1;
        }
        cursor = data_start + end_rel + 9;

        if skip_stream {
            continue;
        }
        let payload = &bytes[data_start..data_end];
        let decoded = if is_flate {
            match inflate_zlib(payload) {
                Ok(v) => v,
                Err(_) => continue,
            }
        } else {
            payload.to_vec()
        };
        let text = String::from_utf8_lossy(&decoded);
        if text.starts_with("%!PS-Adobe")
            || text.starts_with("%AI")
            || text.contains("<x:xmpmeta")
        {
            continue;
        }
        if is_form {
            if let Some(oid) = obj_id {
                form_streams.insert(oid, (form_matrix, text.into_owned()));
                continue;
            }
        }
        if text.contains(" m")
            || text.contains("\nm")
            || text.contains(" re")
            || text.contains(" Do")
            || text.contains(" sh")
        {
            page_ops.push_str(&text);
            page_ops.push('\n');
        }
    }

    // Inline-expand `/Name Do` Form XObject invocations (up to 4 nesting levels)
    let expanded = expand_form_xobjects(&page_ops, &xobject_refs, &form_streams, 0);
    parse_ai_ps_stream(&expanded, media_box, &shadings)
}

fn extract_last_obj_id(dict_slice: &str) -> Option<usize> {
    let idx = dict_slice.rfind(" obj")?;
    let head = dict_slice[..idx].trim_end();
    let mut parts = head.split_whitespace().rev();
    let _gen = parts.next()?.parse::<usize>().ok()?;
    parts.next()?.parse::<usize>().ok()
}

fn extract_pdf_array_str(text: &str, key: &str) -> Option<String> {
    let idx = text.find(key)?;
    let rest = &text[idx + key.len()..];
    let lb = rest.find('[')?;
    let rb = rest[lb..].find(']')?;
    Some(rest[lb + 1..lb + rb].trim().to_owned())
}

fn extract_pdf_resource_map(bytes: &[u8], key: &[u8]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut cursor = 0usize;
    while let Some(pos) = find_bytes(&bytes[cursor..], key) {
        let start = cursor + pos + key.len();
        cursor = start;
        let slice = String::from_utf8_lossy(&bytes[start..(start + 1024).min(bytes.len())]);
        let Some(open) = slice.find("<<") else { continue };
        let Some(close) = slice[open + 2..].find(">>") else { continue };
        let body = &slice[open + 2..open + 2 + close];
        let toks: Vec<&str> = body.split_whitespace().collect();
        let mut i = 0usize;
        while i + 3 < toks.len() {
            if let Some(name) = toks[i].strip_prefix('/') {
                if let (Ok(obj_id), Ok(_gen), "R") =
                    (toks[i + 1].parse::<usize>(), toks[i + 2].parse::<usize>(), toks[i + 3])
                {
                    out.insert(name.to_owned(), obj_id);
                    i += 4;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

fn extract_pdf_shadings(bytes: &[u8]) -> BTreeMap<String, Paint> {
    let name_to_obj = extract_pdf_resource_map(bytes, b"/Shading");
    if name_to_obj.is_empty() {
        return BTreeMap::new();
    }
    // Parse each referenced shading object directly from raw bytes
    let mut obj_to_paint: BTreeMap<usize, Paint> = BTreeMap::new();
    let mut cursor = 0usize;
    while let Some(pos) = find_bytes(&bytes[cursor..], b"/ShadingType") {
        let s_pos = cursor + pos;
        cursor = s_pos + 12;
        let head_start = s_pos.saturating_sub(64);
        let head = String::from_utf8_lossy(&bytes[head_start..s_pos]);
        let Some(oid) = extract_last_obj_id(&head) else { continue };
        let end_rel = find_bytes(&bytes[s_pos..], b"endobj").unwrap_or(bytes.len() - s_pos);
        let body = String::from_utf8_lossy(&bytes[s_pos..s_pos + end_rel.min(4096)]);
        if let Some(paint) = parse_pdf_shading_dict(&body) {
            obj_to_paint.insert(oid, paint);
        }
    }
    let mut out = BTreeMap::new();
    for (name, oid) in name_to_obj {
        if let Some(p) = obj_to_paint.get(&oid) {
            out.insert(name, p.clone());
        }
    }
    out
}

fn parse_pdf_shading_dict(body: &str) -> Option<Paint> {
    let stype = body
        .strip_prefix("/ShadingType")?
        .split_whitespace()
        .next()?
        .parse::<u8>()
        .ok()?;
    let coords_str = extract_pdf_array_str(body, "/Coords")?;
    let coords: Vec<f64> = coords_str
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();

    // Extract all /C0 [r g b] and /C1 [r g b] pairs across Type 2 or stitched Type 3 functions
    let mut c0s: Vec<Color> = Vec::new();
    let mut c1s: Vec<Color> = Vec::new();
    let mut cur = 0usize;
    while let Some(p) = body[cur..].find("/C0") {
        let idx = cur + p;
        cur = idx + 3;
        if let Some(arr) = extract_pdf_array_str(&body[idx..], "/C0") {
            let ns: Vec<f64> = arr.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            if ns.len() >= 3 {
                c0s.push(Color::rgb(ns[0], ns[1], ns[2]));
            }
        }
    }
    cur = 0;
    while let Some(p) = body[cur..].find("/C1") {
        let idx = cur + p;
        cur = idx + 3;
        if let Some(arr) = extract_pdf_array_str(&body[idx..], "/C1") {
            let ns: Vec<f64> = arr.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            if ns.len() >= 3 {
                c1s.push(Color::rgb(ns[0], ns[1], ns[2]));
            }
        }
    }
    let first_col = *c0s.first()?;
    let last_col = *c1s.last().or_else(|| c0s.last())?;
    let mut stops = Vec::new();
    if c0s.len() > 1 {
        let n = c0s.len();
        for (i, &c) in c0s.iter().enumerate() {
            stops.push(GradientStop::new((i as f64) / (n as f64), c));
        }
        stops.push(GradientStop::new(1.0, last_col));
    } else {
        stops.push(GradientStop::new(0.0, first_col));
        stops.push(GradientStop::new(1.0, last_col));
    }

    match stype {
        2 if coords.len() >= 4 => Some(Paint::LinearGradient {
            p0: Vec2::new(coords[0], coords[1]),
            p1: Vec2::new(coords[2], coords[3]),
            stops,
            interp: GradientInterp::Classic,
        }),
        3 if coords.len() >= 6 => {
            let f = Vec2::new(coords[0], coords[1]);
            let c = Vec2::new(coords[3], coords[4]);
            let r = coords[5].abs().max(0.01);
            let focal = if f.dist(c) > 1e-4 { Some(f) } else { None };
            Some(Paint::RadialGradient {
                center: c,
                radius: r,
                focal,
                stops,
                interp: GradientInterp::Classic,
            })
        }
        _ => None,
    }
}

fn expand_form_xobjects(
    src: &str,
    xobject_refs: &BTreeMap<String, usize>,
    forms: &BTreeMap<usize, (Option<String>, String)>,
    depth: usize,
) -> String {
    if depth >= 4 || xobject_refs.is_empty() || !src.contains(" Do") {
        return src.to_owned();
    }
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let trimmed = line.trim();
        let toks: Vec<&str> = trimmed.split_whitespace().collect();
        let mut handled = false;
        if toks.len() >= 2 && toks[toks.len() - 1] == "Do" {
            if let Some(name) = toks[toks.len() - 2].strip_prefix('/') {
                if let Some(&oid) = xobject_refs.get(name) {
                    if let Some((mat_opt, form_body)) = forms.get(&oid) {
                        out.push_str("q\n");
                        if let Some(m) = mat_opt {
                            let _ = writeln!(out, "{m} cm");
                        }
                        let inner = expand_form_xobjects(form_body, xobject_refs, forms, depth + 1);
                        out.push_str(&inner);
                        out.push_str("\nQ\n");
                        handled = true;
                    }
                }
            }
        }
        if !handled {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn extract_pdf_mediabox_bytes(bytes: &[u8]) -> Option<(f64, f64, f64, f64)> {
    let idx = find_bytes(bytes, b"/MediaBox")?;
    let rest = &bytes[idx + 9..(idx + 128).min(bytes.len())];
    let text = String::from_utf8_lossy(rest);
    let lb = text.find('[')?;
    let rb = text[lb..].find(']')?;
    let nums: Vec<f64> = text[lb + 1..lb + rb]
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

/// Parse PDF / AI8 PostScript path operators into a [`Document`] (Illustrator Y-down coords).
fn parse_ai_ps_stream(
    src: &str,
    media_box: Option<(f64, f64, f64, f64)>,
    shadings: &BTreeMap<String, Paint>,
) -> Document {
    // Also detect AI8 %%HiResBoundingBox or %%BoundingBox
    let bbox_hint = media_box.or_else(|| {
        for line in src.lines().take(60) {
            if let Some(rest) = line
                .strip_prefix("%%HiResBoundingBox:")
                .or_else(|| line.strip_prefix("%%BoundingBox:"))
            {
                let nums: Vec<f64> = rest
                    .split_whitespace()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .collect();
                if nums.len() >= 4 {
                    return Some((nums[0], nums[1], nums[2], nums[3]));
                }
            }
        }
        None
    });

    let mut stack: Vec<f64> = Vec::new();
    let mut last_name: Option<String> = None;
    let mut ctm_stack: Vec<Affine2> = vec![Affine2::IDENTITY];
    let mut clip_stack: Vec<Option<Path2D>> = vec![None];
    let mut pending_clip = false;
    let mut fill_color = Color::BLACK;
    let mut stroke_color = Color::BLACK;
    let mut stroke_width = 1.0_f64;

    let mut cur_subpaths: Vec<Subpath> = Vec::new();
    let mut cur_segs: Vec<Segment> = Vec::new();
    let mut cur_pt = Vec2::ZERO;
    let mut start_pt = Vec2::ZERO;
    let mut shapes: Vec<Shape> = Vec::new();
    let mut shape_idx = 0usize;

    let flush_subpath = |segs: &mut Vec<Segment>, closed: bool, sps: &mut Vec<Subpath>| {
        if !segs.is_empty() {
            sps.push(Subpath::new(std::mem::take(segs), closed));
        }
    };

    for raw_line in src.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        for tok in line.split_whitespace() {
            if let Ok(num) = tok.parse::<f64>() {
                stack.push(num);
                continue;
            }
            let ctm = *ctm_stack.last().unwrap_or(&Affine2::IDENTITY);
            match tok {
                "q" => {
                    ctm_stack.push(ctm);
                    let cur_clip = clip_stack.last().cloned().flatten();
                    clip_stack.push(cur_clip);
                }
                "Q" => {
                    if ctm_stack.len() > 1 {
                        ctm_stack.pop();
                    }
                    if clip_stack.len() > 1 {
                        clip_stack.pop();
                    }
                }
                "W" | "W*" => {
                    pending_clip = true;
                    stack.clear();
                }
                "cm" if stack.len() >= 6 => {
                    let n = stack.len();
                    let m = Affine2::new(
                        stack[n - 6],
                        stack[n - 5],
                        stack[n - 4],
                        stack[n - 3],
                        stack[n - 2],
                        stack[n - 1],
                    );
                    if let Some(top) = ctm_stack.last_mut() {
                        *top = top.then(m);
                    }
                    stack.clear();
                }
                "rg" | "Xa" if stack.len() >= 3 => {
                    let n = stack.len();
                    fill_color = Color::rgb(stack[n - 3], stack[n - 2], stack[n - 1]);
                    stack.clear();
                }
                "RG" | "XA" if stack.len() >= 3 => {
                    let n = stack.len();
                    stroke_color = Color::rgb(stack[n - 3], stack[n - 2], stack[n - 1]);
                    stack.clear();
                }
                "g" if !stack.is_empty() => {
                    let g = *stack.last().expect("non-empty");
                    fill_color = Color::rgb(g, g, g);
                    stack.clear();
                }
                "G" if !stack.is_empty() => {
                    let g = *stack.last().expect("non-empty");
                    stroke_color = Color::rgb(g, g, g);
                    stack.clear();
                }
                "k" if stack.len() >= 4 => {
                    let n = stack.len();
                    fill_color = cmyk_to_rgb(stack[n - 4], stack[n - 3], stack[n - 2], stack[n - 1]);
                    stack.clear();
                }
                "K" if stack.len() >= 4 => {
                    let n = stack.len();
                    stroke_color = cmyk_to_rgb(stack[n - 4], stack[n - 3], stack[n - 2], stack[n - 1]);
                    stack.clear();
                }
                "w" if !stack.is_empty() => {
                    stroke_width = stack.pop().unwrap_or(1.0).abs();
                    stack.clear();
                }
                "m" if stack.len() >= 2 => {
                    flush_subpath(&mut cur_segs, false, &mut cur_subpaths);
                    let n = stack.len();
                    let p = ctm.apply(Vec2::new(stack[n - 2], stack[n - 1]));
                    cur_pt = p;
                    start_pt = p;
                    stack.clear();
                }
                "l" | "L" if stack.len() >= 2 => {
                    let n = stack.len();
                    let p = ctm.apply(Vec2::new(stack[n - 2], stack[n - 1]));
                    if cur_pt.dist_sq(p) > 1e-12 {
                        cur_segs.push(Segment::Line(LineSeg::new(cur_pt, p)));
                    }
                    cur_pt = p;
                    stack.clear();
                }
                "c" | "C" if stack.len() >= 6 => {
                    let n = stack.len();
                    let p1 = ctm.apply(Vec2::new(stack[n - 6], stack[n - 5]));
                    let p2 = ctm.apply(Vec2::new(stack[n - 4], stack[n - 3]));
                    let p3 = ctm.apply(Vec2::new(stack[n - 2], stack[n - 1]));
                    cur_segs.push(Segment::Cubic(CubicBez::new(cur_pt, p1, p2, p3)));
                    cur_pt = p3;
                    stack.clear();
                }
                "v" | "V" if stack.len() >= 4 => {
                    let n = stack.len();
                    let p2 = ctm.apply(Vec2::new(stack[n - 4], stack[n - 3]));
                    let p3 = ctm.apply(Vec2::new(stack[n - 2], stack[n - 1]));
                    cur_segs.push(Segment::Cubic(CubicBez::new(cur_pt, cur_pt, p2, p3)));
                    cur_pt = p3;
                    stack.clear();
                }
                "y" | "Y" if stack.len() >= 4 => {
                    let n = stack.len();
                    let p1 = ctm.apply(Vec2::new(stack[n - 4], stack[n - 3]));
                    let p3 = ctm.apply(Vec2::new(stack[n - 2], stack[n - 1]));
                    cur_segs.push(Segment::Cubic(CubicBez::new(cur_pt, p1, p3, p3)));
                    cur_pt = p3;
                    stack.clear();
                }
                "re" if stack.len() >= 4 => {
                    flush_subpath(&mut cur_segs, false, &mut cur_subpaths);
                    let n = stack.len();
                    let x = stack[n - 4];
                    let y = stack[n - 3];
                    let w = stack[n - 2];
                    let h = stack[n - 1];
                    let pts = [
                        ctm.apply(Vec2::new(x, y)),
                        ctm.apply(Vec2::new(x + w, y)),
                        ctm.apply(Vec2::new(x + w, y + h)),
                        ctm.apply(Vec2::new(x, y + h)),
                    ];
                    cur_subpaths.push(Subpath::from_polyline(&pts, true));
                    stack.clear();
                }
                "h" => {
                    if cur_pt.dist_sq(start_pt) > 1e-10 {
                        cur_segs.push(Segment::Line(LineSeg::new(cur_pt, start_pt)));
                    }
                    flush_subpath(&mut cur_segs, true, &mut cur_subpaths);
                    cur_pt = start_pt;
                    stack.clear();
                }
                "f" | "F" | "f*" | "S" | "s" | "B" | "b" | "B*" | "b*" | "n" | "N" => {
                    let force_close = matches!(tok, "f" | "f*" | "s" | "b" | "b*");
                    if force_close && !cur_segs.is_empty() && cur_pt.dist_sq(start_pt) > 1e-10 {
                        cur_segs.push(Segment::Line(LineSeg::new(cur_pt, start_pt)));
                    }
                    flush_subpath(&mut cur_segs, force_close, &mut cur_subpaths);

                    if pending_clip {
                        pending_clip = false;
                        if !cur_subpaths.is_empty() {
                            if let Some(slot) = clip_stack.last_mut() {
                                *slot = Some(Path2D::new(cur_subpaths.clone()));
                            }
                        }
                    }

                    if !matches!(tok, "n" | "N") && !cur_subpaths.is_empty() {
                        shape_idx += 1;
                        let mut sh = Shape::new(
                            format!("ai_{shape_idx}"),
                            Path2D::new(std::mem::take(&mut cur_subpaths)),
                        );
                        sh.clip_path = clip_stack.last().cloned().flatten();
                        let filled = matches!(tok, "f" | "F" | "f*" | "B" | "b" | "B*" | "b*");
                        let stroked = matches!(tok, "S" | "s" | "B" | "b" | "B*" | "b*");
                        sh.fill = if filled {
                            Paint::Solid(fill_color)
                        } else {
                            Paint::None
                        };
                        sh.fill_rule = if matches!(tok, "f*" | "B*" | "b*") {
                            FillRule::EvenOdd
                        } else {
                            FillRule::NonZero
                        };
                        sh.stroke = if stroked {
                            Some(StrokeStyle {
                                paint: Paint::Solid(stroke_color),
                                width: stroke_width,
                                ..Default::default()
                            })
                        } else {
                            None
                        };
                        shapes.push(sh);
                    } else {
                        cur_subpaths.clear();
                    }
                    stack.clear();
                }
                "sh" => {
                    if let Some(sh_name) = last_name.take() {
                        if let Some(paint) = shadings.get(&sh_name) {
                            if let Some(clip_path) = clip_stack.last().cloned().flatten() {
                                shape_idx += 1;
                                let mut sh = Shape::new(format!("ai_{shape_idx}"), clip_path);
                                sh.fill = paint.clone();
                                sh.stroke = None;
                                shapes.push(sh);
                            }
                        }
                    }
                    stack.clear();
                }
                _ => {
                    // Track PDF resource names like `/Sh1` or `/GS0`, ignore other non-path ops
                    if let Some(n) = tok.strip_prefix('/') {
                        last_name = Some(n.to_owned());
                    } else {
                        stack.clear();
                    }
                }
            }
        }
    }

    // Flip PDF/AI Y-up into Clipen's Illustrator Y-down artboard
    let (x0, y0, x1, y1) = bbox_hint.unwrap_or_else(|| {
        let mut bb = clipen_geom::BBox::EMPTY;
        for s in &shapes {
            bb = bb.union(s.path.bbox());
        }
        if bb.is_empty() {
            (0.0, 0.0, 800.0, 600.0)
        } else {
            (bb.min.x, bb.min.y, bb.max.x, bb.max.y)
        }
    });
    let width = (x1 - x0).max(1.0);
    let height = (y1 - y0).max(1.0);
    let flip = Affine2::translate(-x0, y1).then(Affine2::scale(1.0, -1.0));
    for s in &mut shapes {
        s.path = s.path.transform(flip);
        if let Some(cp) = &s.clip_path {
            s.clip_path = Some(cp.transform(flip));
        }
        s.fill = flip_paint(&s.fill, flip);
    }

    Document {
        artboard: Artboard {
            name: "Artboard 1".to_owned(),
            offset: Vec2::ZERO,
            width,
            height,
            units: Units::Pt,
            bleed: 0.0,
            coords: CoordSystem::Illustrator,
            origin: OriginMode::TopLeft,
            background: Some(Color::WHITE),
        },
        extra_artboards: Vec::new(),
        seed: 42,
        active_layer: "default".to_owned(),
        swatches: BTreeMap::new(),
        shapes,
        query_outputs: Vec::new(),
    }
}

fn flip_paint(paint: &Paint, xf: Affine2) -> Paint {
    match paint {
        Paint::LinearGradient {
            p0,
            p1,
            stops,
            interp,
        } => Paint::LinearGradient {
            p0: xf.apply(*p0),
            p1: xf.apply(*p1),
            stops: stops.clone(),
            interp: *interp,
        },
        Paint::RadialGradient {
            center,
            radius,
            focal,
            stops,
            interp,
        } => Paint::RadialGradient {
            center: xf.apply(*center),
            radius: *radius,
            focal: focal.map(|f| xf.apply(f)),
            stops: stops.clone(),
            interp: *interp,
        },
        other => other.clone(),
    }
}

fn cmyk_to_rgb(c: f64, m: f64, y: f64, k: f64) -> Color {
    let r = (1.0 - c.clamp(0.0, 1.0)) * (1.0 - k.clamp(0.0, 1.0));
    let g = (1.0 - m.clamp(0.0, 1.0)) * (1.0 - k.clamp(0.0, 1.0));
    let b = (1.0 - y.clamp(0.0, 1.0)) * (1.0 - k.clamp(0.0, 1.0));
    Color::rgb(r, g, b)
}

fn emit_pdf_path(path: &Path2D, out: &mut String) {
    for sp in &path.subpaths {
        let Some(start) = sp.start() else {
            continue;
        };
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

#[cfg(test)]
mod tests {
    use super::*;
    use clipen_scene::BlendMode;
    use clipen_geom::{circle, rect};

    #[test]
    fn ai_modern_and_ai8_round_trip() {
        let mut doc = Document::default();
        let mut s1 = Shape::new("plate", rect(Vec2::new(20.0, 30.0), 100.0, 60.0, 10.0));
        s1.fill = Paint::Solid(Color::from_u8(30, 41, 59, 255));
        s1.blend_mode = BlendMode::Multiply;
        let mut s2 = Shape::new("dot", circle(Vec2::new(200.0, 100.0), 25.0));
        s2.fill = Paint::Solid(Color::from_u8(56, 189, 248, 255));
        doc.upsert_shape(s1);
        doc.upsert_shape(s2);

        let ai_bytes = export_ai(&doc, AiOptions { crop_marks: true });
        let ai_str = String::from_utf8_lossy(&ai_bytes);
        assert!(ai_str.starts_with("%PDF-1.6"));
        assert!(ai_str.contains("application/vnd.adobe.illustrator"));
        assert!(ai_str.contains("/BM /Multiply"));

        let imported = import_ai(&ai_bytes).expect("modern .ai imports cleanly");
        assert!(imported.shapes.len() >= 2, "got {} shapes", imported.shapes.len());

        let ai8_str = export_ai8(&doc);
        assert!(ai8_str.starts_with("%!PS-Adobe-3.0"));
        assert!(ai8_str.contains("Adobe Illustrator(R) 8.0"));
        let imported8 = import_ai(ai8_str.as_bytes()).expect("classic AI8 .ai imports cleanly");
        assert_eq!(imported8.shapes.len(), 2);
    }

    #[test]
    fn ai_vector_shading_and_form_xobject_round_trip() {
        let mut doc = Document::default();
        let mut s1 = Shape::new("grad_card", rect(Vec2::new(10.0, 10.0), 100.0, 60.0, 8.0));
        s1.fill = Paint::LinearGradient {
            p0: Vec2::new(10.0, 10.0),
            p1: Vec2::new(110.0, 70.0),
            stops: vec![
                GradientStop::new(0.0, Color::from_u8(56, 189, 248, 255)),
                GradientStop::new(1.0, Color::from_u8(124, 58, 237, 255)),
            ],
            interp: GradientInterp::Perceptual,
        };
        s1.stroke = None;
        doc.upsert_shape(s1);

        let ai_bytes = export_ai(&doc, AiOptions::default());
        let imported = import_ai(&ai_bytes).expect("shading .ai imports cleanly");
        assert!(
            imported
                .shapes
                .iter()
                .any(|s| matches!(s.fill, Paint::LinearGradient { .. })),
            "expected LinearGradient preserved across .ai export/import"
        );

        // Synthetic PDF Form XObject (/Fm0 Do) test
        let form_pdf = b"%PDF-1.6\n\
            1 0 obj\n<< /Type /Page /MediaBox [0 0 200 100] /Resources << /XObject << /Fm0 3 0 R >> >> >>\nendobj\n\
            2 0 obj\n<< /Length 28 >>\nstream\nq 1 0 0 1 20 10 cm\n/Fm0 Do\nQ\nendstream\nendobj\n\
            3 0 obj\n<< /Type /XObject /Subtype /Form /Matrix [1 0 0 1 5 5] /Length 22 >>\nstream\n0 0 40 20 re\n1 0 0 rg\nf\nendstream\nendobj\n%%EOF\n";
        let fdoc = import_ai(form_pdf).expect("Form XObject .ai imports cleanly");
        assert_eq!(fdoc.shapes.len(), 1);
        assert!((fdoc.shapes[0].path.area().abs() - 800.0).abs() < 1e-3);
    }
}
