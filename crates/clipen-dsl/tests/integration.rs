use clipen_dsl::{eval_script, EvalOptions};
use clipen_export::{
    export_dxf, export_forma_script, export_manifest_json, export_pdf, export_svg, DxfCurveMode,
    DxfOptions, FormaOptions, PdfOptions, SvgOptions,
};
use clipen_render::{encode_png, render_audit_sheet, render_document};
use clipen_scene::{Document, Session};

const SHOWCASE_SCRIPT: &str = r##"
artboard(w=400, h=260, units="mm", bleed=3, bg="#0f172a");
seed(42);

// Precision MoI3D mounting plate with G2 super-fillet and batch hole cuts
plate = rect(160, 100, at=(30, 30))
      | fillet(all, 16, shape="g2", bulge=1.1)
      | diff(circle(14), at=[(62, 80), (158, 80)])
      | diff(rect_center(46, 16, r=8, at=(110, 80)))
      | fill(linear((30, 30), (190, 130), "#1e293b", "#334155"))
      | stroke("#38bdf8", width=1.4)

// Nested MoI3D conics (ellipse, parabola, hyperbola)
c_ell = conic((220, 110), (360, 110), (290, 25), rho=0.25) | stroke("#34d399", width=1.5)
c_par = conic((220, 110), (360, 110), (290, 25), rho=0.50) | stroke("#fbbf24", width=1.5)
c_hyp = conic((220, 110), (360, 110), (290, 25), rho=0.80) | stroke("#f472b6", width=1.5)

// Double-sided round-capped offset ribbon (Illustrator Outline Stroke / MoI3D Offset)
ribbon = curve_through([(30, 185), (75, 155), (120, 205), (170, 170)])
       | offset(4.5, join="round", bothsides=true, capends=true)
       | fill(oklch(0.72, 0.16, 220))
       | stroke("#f8fafc", width=0.8)

// Expanding radial-step circular array + MoI3D Boolean Merge lens
ring_dots = circle(3.2, at=(255, 185))
          | array_circular(10, center=(235, 185), angle=360, radial_step=1.6)
          | fill("#38bdf8")
          | no_stroke()

vesica = circle(24, at=(325, 185))
       | merge(circle(24, at=(349, 185)))
       | fill("#a855f7", rule="evenodd")
       | opacity(0.75)
       | stroke("#e9d5ff", width=1.0)

// Built-in geometric vector typography + rigid text-on-path
title = text("CLIPEN 0.1", size=14, at=(30, 240), tracking=1.2, outlines=true)
      | fill("#f8fafc")
      | no_stroke()

arc_guide = arc(center=(290, 255), r=70, start=210, end=330) | hide()
curved_lbl = text_on_path("MOI3D X SVG", arc_guide, size=9, outlines=true, rigid=true)
           | fill("#fbbf24")
           | no_stroke()

contrast("#f8fafc", "#0f172a")
clearance(plate, ribbon)
"##;

#[test]
fn full_pipeline_eval_and_all_exporters() {
    let doc = eval_script(SHOWCASE_SCRIPT, &Document::default(), EvalOptions { strict: false })
        .expect("showcase script evaluates cleanly");
    assert!(doc.shapes.len() >= 8);
    assert!(doc.query_outputs.iter().any(|q| q.contains("AAA")));

    // Clean & compact SVG
    let svg = export_svg(&doc, SvgOptions::default());
    let svg_min = export_svg(&doc, SvgOptions { compact: true, precision: 2, ..SvgOptions::default() });
    assert!(svg.starts_with("<svg ") && svg.contains("</svg>"));
    assert!(svg_min.len() < svg.len());

    // PDF 1.7 structural validity
    let pdf = export_pdf(&doc, PdfOptions { crop_marks: true });
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.starts_with("%PDF-1.7"));
    assert!(pdf_str.contains("xref"));
    assert!(pdf_str.ends_with("%%EOF\n"));

    // DXF R2000 spline & polyline modes
    let dxf = export_dxf(&doc, DxfOptions::default());
    let dxf_poly = export_dxf(
        &doc,
        DxfOptions {
            mode: DxfCurveMode::Polylines,
            polyline_tol: 0.1,
        },
    );
    assert!(dxf.contains("AC1015") && dxf.contains("SPLINE") && dxf.ends_with("EOF\n"));
    assert!(dxf_poly.contains("LWPOLYLINE") && dxf_poly.ends_with("EOF\n"));

    // Forma 2D profile bridge (extrude2d + native holes + PBR mat!)
    let forma = export_forma_script(&doc, FormaOptions::default());
    assert!(forma.contains("extrude2d("));
    assert!(forma.contains("holes=["));
    assert!(forma.contains("| mat("));

    // Manifest JSON
    let manifest = export_manifest_json(&doc);
    assert!(manifest.contains("\"version\":\"0.1.0\""));
    assert!(manifest.contains("\"plate\""));

    // Software AA PNG + 4-panel Visual Audit Sheet
    let img = render_document(&doc, 320, 208);
    let png = encode_png(img.width, img.height, &img.pixels);
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");

    let audit = render_audit_sheet(&doc, 200, 130);
    let audit_png = encode_png(audit.width, audit.height, &audit.pixels);
    assert_eq!(&audit_png[0..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn strict_mode_rejects_open_filled_path_and_session_rolls_back() {
    let mut sess = Session::new();
    let base = eval_script(
        "box1 = rect(50, 50, at=(10, 10)) | fill(\"#ff0000\")",
        sess.current(),
        EvalOptions { strict: true },
    )
    .expect("valid closed filled rect");
    sess.commit(base);
    sess.checkpoint("clean");

    let bad = eval_script(
        "open_bad = line((0, 0), (50, 50)) | fill(\"#00ff00\")",
        sess.current(),
        EvalOptions { strict: true },
    );
    assert!(bad.is_err(), "strict mode must reject filled open path");

    // Mutate then rollback in O(1)
    let next = eval_script(
        "c2 = circle(20, at=(80, 80)) | fill(\"#0000ff\")",
        sess.current(),
        EvalOptions { strict: true },
    )
    .expect("circle ok");
    sess.commit(next);
    assert_eq!(sess.current().shapes.len(), 2);

    sess.rollback("clean").expect("rollback ok");
    assert_eq!(sess.current().shapes.len(), 1);
}

#[test]
fn cad_coords_and_moi3d_edit_suite() {
    let script = r#"
        artboard(w=200, h=200, units="mm");
        coords("cad");
        origin("center");
        a = line((-40, 0), (-15, 25))
        b = line((40, 0), (15, 25))
        v = a | extend(mutual=b)
        bl = a | blend(b, cont="g3", bulge=1.2)
        sp = spiral(5, 30, turns=2.5)
        gr = gear(12, module=2.0) | hatch(angle=45, spacing=3.0)
        sq = squircle(60, 40, n=4) | rebuild(points=16)
    "#;
    let doc = eval_script(script, &Document::default(), EvalOptions::default())
        .expect("CAD mode & MoI3D edit suite ok");
    assert_eq!(doc.shapes.len(), 7);
    assert!(doc.find_shape("v").expect("v").path.perimeter() > 60.0);
    assert!(doc.find_shape("gr").expect("gr").path.subpaths.len() > 2);
}

#[test]
fn illustrator_v02_features_and_ai_round_trip() {
    use clipen_export::{export_ai, export_ai8, import_ai, AiOptions};

    let script = r##"
        artboard(w=420, h=280, units="mm", bleed=3, bg="#0f172a");
        swatch("accent", "#38bdf8");
        swatch("warm", "#f59e0b");
        seed(7);

        // Inverted-round ticket card + multi-stroke Appearance Stack + Freeform Gradient
        ticket = rect(140, 76, at=(24, 24))
               | fillet(all, 14, shape="inverted")
               | fill(freeform([(40, 40, "#38bdf8", 45), (140, 80, "#a855f7", 45), (90, 30, "#f472b6", 35)]))
               | stroke("#f8fafc", width=2.2)
               | add_stroke("#0f172a", width=0.8)

        // Flag-warped ribbon text
        banner = text("ILLUSTRATOR", size=14, at=(200, 72), outlines=true)
               | warp("flag", bend=45)
               | fill(linear((200, 40), (380, 90), "#38bdf8", "#f472b6", interp="perceptual"))
               | no_stroke()

        // Brick-row flip repeat wallpaper tile
        motif = poly(6, 9, at=(38, 146))
              | repeat_grid(4, 3, 24, 20, tile="brick_row", offset=0.5, flip_row="h")
              | fill("#34d399")
              | opacity(0.85)
              | blend_mode("screen")
              | stroke("#064e3b", width=0.7)

        // Variable-width stroke + Calligraphic brush + Arrowhead line + Scribble
        taper = curve_through([(165, 160), (205, 130), (245, 185), (285, 145)])
              | stroke_profile([(0.0, 0.5, 0.5), (0.5, 5.5, 2.0), (1.0, 0.4, 0.4)])
              | fill("#fbbf24")
              | no_stroke()

        callig = curve_through([(165, 225), (210, 200), (255, 240), (295, 210)])
               | brush_calligraphic(angle=35, roundness=0.22, size=8.0)
               | fill("#f472b6")
               | no_stroke()

        arrow_l = line((310, 140), (395, 140))
                | stroke("#38bdf8", width=2.0, arrow_start="dot", arrow_end="stealth", arrow_scale=1.3)

        scrib = circle(26, at=(352, 205))
              | scribble(angle=35, spacing=3.2, curviness=0.5, variation=1.8)
              | no_fill()
              | stroke("#a855f7", width=0.9)

        dim1 = dim_linear((24, 100), (164, 100), offset=14, arrow=3.5, size=6.5)
             | no_fill()
             | stroke("#94a3b8", width=0.7)
    "##;

    let doc = eval_script(script, &Document::default(), EvalOptions::default())
        .expect("v0.2 Illustrator showcase evaluates");
    assert_eq!(doc.shapes.len(), 8);

    // SVGOMG CSS export with :root swatches & deduplicated <style>
    let svg_css = export_svg(
        &doc,
        SvgOptions {
            compact: true,
            precision: 2,
            css_style_tag: true,
            responsive: true,
            include_swatches_css: true,
        },
    );
    assert!(svg_css.contains("<style>:root{--accent:#38bdf8;--warm:#f59e0b;}"));
    assert!(svg_css.contains("mix-blend-mode:screen"));

    // Modern PDF-compatible .ai with OCG layers, ExtGState blend modes & XMP
    let ai_bytes = export_ai(&doc, AiOptions { crop_marks: true });
    let ai_txt = String::from_utf8_lossy(&ai_bytes);
    assert!(ai_txt.contains("application/vnd.adobe.illustrator"));
    assert!(ai_txt.contains("/BM /Screen"));
    let imported = import_ai(&ai_bytes).expect("modern .ai re-imports cleanly");
    assert!(imported.shapes.len() >= 6);

    // Classic AI8 PostScript .ai round-trip
    let ai8 = export_ai8(&doc);
    let imported8 = import_ai(ai8.as_bytes()).expect("AI8 .ai re-imports cleanly");
    assert!(imported8.shapes.len() >= 6);
}

#[test]
fn v03_svg_import_pdf_shading_multi_artboard_and_text_box() {
    let script = r##"
        artboard("Desktop", w=240, h=140, units="mm", bg="#0b1120");
        artboard("Mobile", w=100, h=160, at=(260, 0), units="mm", bg="#0f172a");

        hero = rect(180, 90, at=(30, 25))
             | fillet(all, 14, shape="inverted")
             | fill(linear((30, 25), (210, 115), "#38bdf8", "#a855f7", interp="perceptual"));

        orb = circle(28, at=(310, 60))
            | fill(radial((310, 60), 28, "#f59e0b", "#be123c", focal=(302, 52), interp="perceptual"));

        copy = text_box("PURE RUST VECTOR ENGINE FOR AI AGENTS", w=80, size=8, leading=1.4, align="center", at=(270, 110))
             | fill("#ffffff");
    "##;
    let doc = eval_script(script, &Document::default(), EvalOptions::default())
        .expect("v0.3 multi-artboard + text_box eval ok");
    assert_eq!(doc.all_artboards().len(), 2);
    assert!(doc.find_shape("copy").expect("copy").path.subpaths.len() > 10);

    // Multi-page PDF with native /ShadingType 2 (axial) & /ShadingType 3 (radial)
    let pdf = export_pdf(&doc, PdfOptions { crop_marks: false });
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.contains("/Count 2"));
    assert!(pdf_str.contains("/ShadingType 2"));
    assert!(pdf_str.contains("/ShadingType 3"));
    assert!(pdf_str.contains("/FunctionType 3"));

    // Multi-page modern .ai with native vector shadings + OCG layers
    let ai = clipen_export::export_ai(&doc, clipen_export::AiOptions { crop_marks: false });
    let ai_str = String::from_utf8_lossy(&ai);
    assert!(ai_str.contains("/Count 2"));
    assert!(ai_str.contains("/ShadingType 2"));
    assert!(ai_str.contains("/ShadingType 3"));

    // Pure-Rust SVG round-trip import
    let svg = export_svg(&doc, SvgOptions::default());
    let re = clipen_export::import_svg(&svg).expect("SVG round-trip import ok");
    assert!(re.shapes.len() >= 3);
}
