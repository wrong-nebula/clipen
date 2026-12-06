//! Real-world `.svg` / `.ai` corpus regression suite, pixel-fidelity round-trip checks,
//! prepress verification, and `Document::repair` auto-heal tests.

use clipen_export::{
    export_ai, export_forma_script, export_pdf, export_svg, import_ai, import_svg, trace_png,
    AiOptions, FormaOptions, PdfOptions, SvgOptions, TraceOptions,
};
use clipen_geom::{circle, rect, LineSeg, Path2D, Segment, Subpath, Vec2};
use clipen_render::{encode_png, render_document};
use clipen_scene::{
    Artboard, Color, Document, FillRule, GradientInterp, GradientStop, Paint, Shape, Units,
};

fn mean_abs_rgb_diff(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mut sum = 0.0;
    let mut count = 0usize;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            sum += (f64::from(pa[c]) - f64::from(pb[c])).abs();
            count += 1;
        }
    }
    sum / (count.max(1) as f64)
}

#[test]
fn figma_style_svg_symbol_mask_evenodd_rgba_and_gradient() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200">
      <defs>
        <linearGradient id="brand" x1="0" y1="0" x2="320" y2="200">
          <stop offset="0%" stop-color="#38bdf8"/>
          <stop offset="100%" stop-color="#4ade80"/>
        </linearGradient>
        <clipPath id="frame"><rect x="10" y="10" width="300" height="180" rx="12"/></clipPath>
        <mask id="softMask"><circle cx="160" cy="100" r="80" fill="white"/></mask>
        <symbol id="badgeIcon" viewBox="0 0 24 24">
          <path d="M12 2 L22 12 L12 22 L2 12 Z"/>
        </symbol>
      </defs>
      <g clip-path="url(#frame)">
        <rect id="bg" x="0" y="0" width="320" height="200" fill="url(#brand)" mask="url(#softMask)"/>
        <path id="donut" fill-rule="evenodd" fill="rgba(248, 250, 252, 0.9)"
              d="M160 40 A60 60 0 1 0 160 160 A60 60 0 1 0 160 40 Z M160 70 A30 30 0 1 1 160 130 A30 30 0 1 1 160 70 Z"/>
        <use id="scaled_sym" href="#badgeIcon" x="24" y="24" width="48" height="48" fill="#0f172a" fill-opacity="0.8"/>
        <text id="lbl" x="160" y="182" font-size="16" text-anchor="middle" fill="#0f172a">FIGMA CORPUS</text>
      </g>
    </svg>"##;

    let doc = import_svg(svg).expect("figma svg imports cleanly");
    assert_eq!(doc.artboard.width, 320.0);
    assert_eq!(doc.artboard.height, 200.0);
    assert_eq!(doc.shapes.len(), 4);

    let bg = doc.find_shape("bg").expect("bg present");
    assert!(matches!(bg.fill, Paint::LinearGradient { .. }));
    assert!(bg.clip_path.is_some(), "inherited group clipPath applied");
    assert!(bg.opacity_mask.is_some(), "mask url(#softMask) applied");

    let donut = doc.find_shape("donut").expect("donut present");
    assert_eq!(donut.fill_rule, FillRule::EvenOdd);
    if let Paint::Solid(c) = donut.fill {
        assert!((c.a - 0.9).abs() < 1e-3, "rgba alpha parsed: {}", c.a);
    } else {
        panic!("expected rgba solid fill");
    }

    let sym = doc.find_shape("scaled_sym").expect("symbol <use> present");
    let sb = sym.path.bbox();
    // Symbol 24x24 diamond (span 20x20) scaled 2x -> span 40x40 near (24,24)
    assert!((sb.width() - 40.0).abs() < 1.0, "scaled width {}", sb.width());
    assert!((sb.height() - 40.0).abs() < 1.0, "scaled height {}", sb.height());
    if let Paint::Solid(c) = sym.fill {
        assert!((c.a - 0.8).abs() < 1e-3, "fill-opacity applied: {}", c.a);
    }

    let img = render_document(&doc, 320, 200);
    assert!(img.pixels.iter().any(|&v| v != 0), "corpus renders non-empty pixels");
}

#[test]
fn svg_and_ai_round_trip_pixel_fidelity_and_prepress_marks() {
    let mut doc = Document {
        artboard: Artboard {
            width: 200.0,
            height: 140.0,
            units: Units::Mm,
            bleed: 4.0,
            background: Some(Color::from_u8(15, 23, 42, 255)),
            ..Artboard::default()
        },
        ..Document::default()
    };

    let mut plate = Shape::new("plate", rect(Vec2::new(24.0, 20.0), 152.0, 100.0, 12.0));
    plate.fill = Paint::LinearGradient {
        p0: Vec2::new(24.0, 20.0),
        p1: Vec2::new(176.0, 120.0),
        stops: vec![
            GradientStop::new(0.0, Color::from_u8(56, 189, 248, 255)),
            GradientStop::new(1.0, Color::from_u8(37, 99, 235, 255)),
        ],
        interp: GradientInterp::Classic,
    };
    plate.stroke = None;
    doc.upsert_shape(plate);

    let mut disc = Shape::new("disc", circle(Vec2::new(100.0, 70.0), 28.0));
    disc.fill = Paint::Solid(Color::from_u8(245, 158, 11, 255));
    disc.stroke = None;
    doc.upsert_shape(disc);

    // Verify press-ready PDF & AI prepress metadata + Registration CMYK marks + process bar
    let pdf = export_pdf(&doc, PdfOptions { crop_marks: true });
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.contains("/BleedBox"), "PDF emits /BleedBox");
    assert!(pdf_str.contains("/TrimBox"), "PDF emits /TrimBox");
    assert!(pdf_str.contains("1 1 1 1 K"), "PDF emits CMYK registration marks");
    assert!(pdf_str.contains("1.00 0.00 0.00 0.00 k"), "PDF emits CMYK process color bar");

    let ai = export_ai(&doc, AiOptions { crop_marks: true });
    let ai_str = String::from_utf8_lossy(&ai);
    assert!(ai_str.contains("/BleedBox"), "AI emits /BleedBox");
    assert!(ai_str.contains("1 1 1 1 K"), "AI emits CMYK registration marks");
    assert!(ai_str.contains("1.00 0.00 0.00 0.00 k"), "AI emits CMYK process color bar");

    // Round-trip SVG and verify rendered pixel fidelity
    let svg_out = export_svg(&doc, SvgOptions::default());
    let reimported = import_svg(&svg_out).expect("reimport exported svg");
    let orig_img = render_document(&doc, 200, 140);
    let rt_img = render_document(&reimported, 200, 140);
    let mae = mean_abs_rgb_diff(&orig_img.pixels, &rt_img.pixels);
    assert!(mae < 4.0, "SVG round-trip MAE too high: {mae:.2}/255");

    // Round-trip modern .ai and confirm shading gradient survives
    let ai_doc = import_ai(&ai).expect("reimport modern .ai");
    assert!(
        ai_doc.shapes.iter().any(|s| matches!(s.fill, Paint::LinearGradient { .. })),
        "modern .ai shading survives round-trip"
    );
}

#[test]
fn document_repair_heals_open_fills_slivers_and_degenerate_segments() {
    let mut doc = Document::default();

    // 1) Open filled triangle (missing closing edge) + zero-length duplicate segment
    let open_tri = Path2D::new(vec![Subpath::new(
        vec![
            Segment::Line(LineSeg::new(Vec2::new(20.0, 20.0), Vec2::new(120.0, 20.0))),
            Segment::Line(LineSeg::new(Vec2::new(120.0, 20.0), Vec2::new(120.0, 20.0))), // degenerate
            Segment::Line(LineSeg::new(Vec2::new(120.0, 20.0), Vec2::new(70.0, 110.0))),
        ],
        false,
    )]);
    let mut s1 = Shape::new("open_tri", open_tri);
    s1.fill = Paint::Solid(Color::from_u8(56, 189, 248, 255));
    doc.upsert_shape(s1);

    // 2) Single open line with accidental fill
    let open_line = Path2D::new(vec![Subpath::new(
        vec![Segment::Line(LineSeg::new(Vec2::new(10.0, 10.0), Vec2::new(90.0, 10.0)))],
        false,
    )]);
    let mut s2 = Shape::new("bad_line", open_line);
    s2.fill = Paint::Solid(Color::from_u8(255, 0, 0, 255));
    doc.upsert_shape(s2);

    // 3) Zero-area closed collinear sliver
    let sliver = Path2D::new(vec![Subpath::new(
        vec![
            Segment::Line(LineSeg::new(Vec2::new(200.0, 50.0), Vec2::new(260.0, 50.0))),
            Segment::Line(LineSeg::new(Vec2::new(260.0, 50.0), Vec2::new(200.0, 50.0))),
        ],
        true,
    )]);
    let mut s3 = Shape::new("sliver", sliver);
    s3.fill = Paint::Solid(Color::from_u8(16, 185, 129, 255));
    doc.upsert_shape(s3);

    let before = doc.lint();
    assert!(!before.is_clean(), "dirty doc should fail lint before repair");
    assert_eq!(before.open_fills, 2);
    assert_eq!(before.slivers, 1);

    let rep = doc.repair();
    assert_eq!(rep.collapsed_segments, 1);
    assert_eq!(rep.closed_open_fills, 1);
    assert_eq!(rep.cleared_line_fills, 1);
    assert_eq!(rep.dropped_slivers, 1);
    assert_eq!(rep.shapes_touched, 3);

    let after = doc.lint();
    assert!(after.is_clean(), "repaired doc must pass strict lint: {:?}", after.warnings);
}

#[test]
fn png_trace_round_trip_recovers_clean_vectors_with_high_iou() {
    // Render a crisp 2-color geometric badge to PNG, trace it back to Bezier vectors,
    // and verify clean lint, valid SVG/AI/Forma exports, and >85% foreground IoU.
    let mut doc = Document {
        artboard: Artboard {
            width: 240.0,
            height: 180.0,
            units: Units::Px,
            bleed: 0.0,
            background: Some(Color::from_u8(10, 14, 24, 255)),
            ..Artboard::default()
        },
        ..Document::default()
    };
    let mut badge = Shape::new("badge", rect(Vec2::new(30.0, 26.0), 180.0, 128.0, 18.0));
    badge.fill = Paint::Solid(Color::from_u8(56, 189, 248, 255));
    badge.stroke = None;
    doc.upsert_shape(badge);

    let mut emblem = Shape::new("emblem", circle(Vec2::new(120.0, 90.0), 38.0));
    emblem.fill = Paint::Solid(Color::from_u8(245, 158, 11, 255));
    emblem.stroke = None;
    doc.upsert_shape(emblem);

    let src_img = render_document(&doc, 240, 180);
    let png_bytes = encode_png(src_img.width, src_img.height, &src_img.pixels);

    let traced = trace_png(
        &png_bytes,
        TraceOptions {
            colors: 3,
            tol: 1.2,
            min_area: 20.0,
        },
    )
    .expect("trace_png succeeds");
    assert!(traced.shapes.len() >= 2, "expected >=2 traced color layers, got {}", traced.shapes.len());
    assert!(traced.lint().is_clean(), "traced doc must pass strict lint: {:?}", traced.lint().warnings);

    // Verify traced vectors export cleanly to SVG, modern .ai, and Forma 3D bridge
    let svg = export_svg(&traced, SvgOptions::default());
    assert!(svg.contains("<path"));
    let ai = export_ai(&traced, AiOptions { crop_marks: false });
    assert!(String::from_utf8_lossy(&ai).contains("application/vnd.adobe.illustrator"));
    let forma = export_forma_script(&traced, FormaOptions::default());
    assert!(forma.contains("extrude2d("));

    // Re-render traced vectors and compute foreground silhouette IoU vs original PNG
    let rt_img = render_document(&traced, 240, 180);
    let is_fg = |px: &[u8]| (i32::from(px[0]) - 10).abs() + (i32::from(px[1]) - 14).abs() + (i32::from(px[2]) - 24).abs() > 45;
    let (mut inter, mut uni) = (0usize, 0usize);
    for (a, b) in src_img.pixels.chunks_exact(4).zip(rt_img.pixels.chunks_exact(4)) {
        let fa = is_fg(a);
        let fb = is_fg(b);
        if fa && fb {
            inter += 1;
        }
        if fa || fb {
            uni += 1;
        }
    }
    let iou = (inter as f64) / (uni.max(1) as f64);
    assert!(iou > 0.90, "traced silhouette IoU too low: {iou:.3}");
}
