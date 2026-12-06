//! 4-Panel Visual Audit Sheet for blind-critic / agent visual inspection (zero GPU):
//! - Top-Left: Final AA artwork render
//! - Top-Right: Wireframe + Bezier control polygon & handle overlay
//! - Bottom-Left: Curvature comb (verifies G2/G3 smoothness & spots kinks/pinches)
//! - Bottom-Right: Artboard bounds, bleed frame, and per-shape bounding boxes

use clipen_geom::{path::DEFAULT_CUBIC_TOL, Affine2, Vec2};
use clipen_scene::{Color, Document};

use crate::raster::{render_document, RgbaImage};

/// Render a 4-panel visual diagnostic contact sheet (`2x2` grid of `panel_w x panel_h`).
pub fn render_audit_sheet(doc: &Document, panel_w: u32, panel_h: u32) -> RgbaImage {
    let mut sheet = RgbaImage::new(panel_w * 2, panel_h * 2, Color::from_u8(15, 23, 42, 255));

    // Panel 1: Clean final render
    let p1 = render_document(doc, panel_w, panel_h);
    sheet.blit(&p1, 0, 0);

    let ab = &doc.artboard;
    let sx = f64::from(panel_w) / (ab.width + 2.0 * ab.bleed).max(1e-6);
    let sy = f64::from(panel_h) / (ab.height + 2.0 * ab.bleed).max(1e-6);
    let scale = sx.min(sy) * 0.92;
    let ox = (f64::from(panel_w) - ab.width * scale) * 0.5;
    let oy = (f64::from(panel_h) - ab.height * scale) * 0.5;
    let doc_to_px = Affine2::translate(ox, oy)
        .then(Affine2::scale(scale, scale))
        .then(ab.to_svg_transform());

    // Panel 2: Wireframe + Bezier control polygons & handles
    let mut p2 = RgbaImage::new(panel_w, panel_h, Color::from_u8(15, 23, 42, 255));
    let wire_col = Color::from_u8(56, 189, 248, 255);
    let handle_col = Color::from_u8(251, 146, 60, 180);
    let anchor_col = Color::from_u8(248, 113, 113, 255);
    for shape in &doc.shapes {
        if !shape.visible {
            continue;
        }
        let px_path = shape.path.transform(doc_to_px);
        for sp in &px_path.subpaths {
            let pts = sp.flatten(0.4);
            for w in pts.windows(2) {
                p2.draw_line(w[0], w[1], wire_col, 1.2);
            }
            if sp.closed && pts.len() >= 2 {
                p2.draw_line(pts[pts.len() - 1], pts[0], wire_col, 1.2);
            }
            for c in sp.to_cubics(DEFAULT_CUBIC_TOL) {
                p2.draw_line(c.p0, c.p1, handle_col, 0.8);
                p2.draw_line(c.p3, c.p2, handle_col, 0.8);
                p2.draw_disc(c.p0, 2.0, anchor_col);
                p2.draw_disc(c.p3, 2.0, anchor_col);
            }
        }
    }
    sheet.blit(&p2, panel_w, 0);

    // Panel 3: Curvature comb (hairs along normal scaled by curvature magnitude)
    let mut p3 = RgbaImage::new(panel_w, panel_h, Color::from_u8(15, 23, 42, 255));
    let comb_col = Color::from_u8(52, 211, 153, 210);
    let curve_col = Color::from_u8(226, 232, 240, 255);
    for shape in &doc.shapes {
        if !shape.visible {
            continue;
        }
        let px_path = shape.path.transform(doc_to_px);
        for sp in &px_path.subpaths {
            for c in sp.to_cubics(DEFAULT_CUBIC_TOL) {
                let mut prev = c.p0;
                for i in 1..=16_u32 {
                    let t = f64::from(i) / 16.0;
                    let cur = c.eval(t);
                    p3.draw_line(prev, cur, curve_col, 1.0);
                    let k = c.curvature(t);
                    if k.abs() > 1e-4 {
                        let n = c.tangent(t).perp();
                        let hair_len = (k * 600.0).clamp(-26.0, 26.0);
                        p3.draw_line(cur, cur + n * hair_len, comb_col, 0.8);
                    }
                    prev = cur;
                }
            }
        }
    }
    sheet.blit(&p3, 0, panel_h);

    // Panel 4: Artboard frame, bleed box, and per-shape bounding boxes
    let mut p4 = RgbaImage::new(panel_w, panel_h, Color::from_u8(248, 250, 252, 255));
    let ab_col = Color::from_u8(15, 23, 42, 255);
    let bleed_col = Color::from_u8(239, 68, 68, 200);
    let bb_col = Color::from_u8(59, 130, 246, 200);
    let draw_box = |img: &mut RgbaImage, x0: f64, y0: f64, x1: f64, y1: f64, col: Color, w: f64| {
        let a = Vec2::new(x0, y0);
        let b = Vec2::new(x1, y0);
        let c = Vec2::new(x1, y1);
        let d = Vec2::new(x0, y1);
        img.draw_line(a, b, col, w);
        img.draw_line(b, c, col, w);
        img.draw_line(c, d, col, w);
        img.draw_line(d, a, col, w);
    };
    draw_box(&mut p4, ox, oy, ox + ab.width * scale, oy + ab.height * scale, ab_col, 1.5);
    if ab.bleed > 0.0 {
        let bp = ab.bleed * scale;
        draw_box(
            &mut p4,
            ox - bp,
            oy - bp,
            ox + ab.width * scale + bp,
            oy + ab.height * scale + bp,
            bleed_col,
            1.0,
        );
    }
    for shape in &doc.shapes {
        if !shape.visible {
            continue;
        }
        let px_path = shape.path.transform(doc_to_px);
        let bb = px_path.bbox();
        if !bb.is_empty() {
            draw_box(&mut p4, bb.min.x, bb.min.y, bb.max.x, bb.max.y, bb_col, 1.0);
        }
    }
    sheet.blit(&p4, panel_w, panel_h);

    // Subtle 2px divider cross between panels
    let div = Color::from_u8(71, 85, 105, 255);
    sheet.draw_line(
        Vec2::new(f64::from(panel_w), 0.0),
        Vec2::new(f64::from(panel_w), f64::from(panel_h * 2)),
        div,
        1.5,
    );
    sheet.draw_line(
        Vec2::new(0.0, f64::from(panel_h)),
        Vec2::new(f64::from(panel_w * 2), f64::from(panel_h)),
        div,
        1.5,
    );
    sheet
}
