//! Zero-dependency deterministic JSON manifest serializer.

use std::fmt::Write as _;

use clipen_scene::Document;

/// Escape a string for safe JSON output.
pub fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Export deterministic JSON manifest for [`Document`].
pub fn export_manifest_json(doc: &Document) -> String {
    let lint = doc.lint();
    let ab = &doc.artboard;
    let mut out = String::with_capacity(1024);
    let _ = write!(
        out,
        "{{\"version\":\"0.1.0\",\"artboard\":{{\"width\":{:.4},\"height\":{:.4},\"units\":{},\"bleed\":{:.4}}},\"lint\":{{\"clean\":{},\"self_intersections\":{},\"open_fills\":{},\"slivers\":{},\"out_of_bounds\":{}}},\"shapes\":[",
        ab.width,
        ab.height,
        escape_json_str(ab.units.suffix()),
        ab.bleed,
        lint.is_clean(),
        lint.self_intersections,
        lint.open_fills,
        lint.slivers,
        lint.out_of_bounds
    );
    for (i, s) in doc.shapes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let bb = s.path.bbox();
        let _ = write!(
            out,
            "{{\"name\":{},\"layer\":{},\"subpaths\":{},\"closed\":{},\"open\":{},\"segments\":{},\"area\":{:.4},\"perimeter\":{:.4},\"bbox\":[{:.4},{:.4},{:.4},{:.4}]}}",
            escape_json_str(&s.name),
            escape_json_str(&s.layer),
            s.path.subpaths.len(),
            s.path.closed_count(),
            s.path.open_count(),
            s.path.segment_count(),
            s.path.area(),
            s.path.perimeter(),
            if bb.is_empty() { 0.0 } else { bb.min.x },
            if bb.is_empty() { 0.0 } else { bb.min.y },
            if bb.is_empty() { 0.0 } else { bb.max.x },
            if bb.is_empty() { 0.0 } else { bb.max.y },
        );
    }
    out.push_str("]}\n");
    out
}
