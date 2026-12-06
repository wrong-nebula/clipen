//! Zero-GPU pure-Rust 4x4 supersampled scanline-AA software rasterizer.

use clipen_geom::{Affine2, Path2D, Vec2};
use clipen_scene::{BlendMode, Color, Document, FillRule, Paint, StrokeAlign};
use clipen_topo::{build_arrowhead, expand_stroke, offset_curve, OffsetOptions};

/// RGBA8 software framebuffer.
#[derive(Debug, Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32, bg: Color) -> Self {
        let [r, g, b, a] = bg.to_u8();
        let count = (width as usize) * (height as usize);
        let mut pixels = Vec::with_capacity(count * 4);
        for _ in 0..count {
            pixels.extend_from_slice(&[r, g, b, a]);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Color, cov: f64) {
        self.blend_pixel_mode(x, y, color, cov, BlendMode::Normal);
    }

    #[inline]
    pub fn blend_pixel_mode(
        &mut self,
        x: i32,
        y: i32,
        color: Color,
        cov: f64,
        mode: BlendMode,
    ) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let sa = (color.a * cov).clamp(0.0, 1.0);
        if sa < 1e-4 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let dr = f64::from(self.pixels[idx]) / 255.0;
        let dg = f64::from(self.pixels[idx + 1]) / 255.0;
        let db = f64::from(self.pixels[idx + 2]) / 255.0;
        let da = f64::from(self.pixels[idx + 3]) / 255.0;

        let out_a = sa + da * (1.0 - sa);
        if out_a < 1e-6 {
            return;
        }
        let (br, bg, bb) = mode.blend_rgb((color.r, color.g, color.b), (dr, dg, db));
        let sr = (1.0 - da) * color.r + da * br;
        let sg = (1.0 - da) * color.g + da * bg;
        let sb = (1.0 - da) * color.b + da * bb;

        let out_r = (sr * sa + dr * da * (1.0 - sa)) / out_a;
        let out_g = (sg * sa + dg * da * (1.0 - sa)) / out_a;
        let out_b = (sb * sa + db * da * (1.0 - sa)) / out_a;

        self.pixels[idx] = (out_r.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }

    /// Crisp antialiased Wu-style line segment for wireframe / audit overlays.
    pub fn draw_line(&mut self, a: Vec2, b: Vec2, color: Color, thickness: f64) {
        let steps = (a.dist(b).ceil() as usize).max(1);
        let r = (thickness * 0.5).max(0.5);
        let ri = r.ceil() as i32;
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let p = a.lerp(b, t);
            let cx = p.x.floor() as i32;
            let cy = p.y.floor() as i32;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    let px = cx + dx;
                    let py = cy + dy;
                    let d = Vec2::new(f64::from(px) + 0.5, f64::from(py) + 0.5).dist(p);
                    let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(px, py, color, cov);
                    }
                }
            }
        }
    }

    pub fn draw_disc(&mut self, c: Vec2, r: f64, color: Color) {
        let ri = (r + 1.0).ceil() as i32;
        let cx = c.x.floor() as i32;
        let cy = c.y.floor() as i32;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                let px = cx + dx;
                let py = cy + dy;
                let d = Vec2::new(f64::from(px) + 0.5, f64::from(py) + 0.5).dist(c);
                let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, color, cov);
                }
            }
        }
    }

    pub fn blit(&mut self, src: &Self, dst_x: u32, dst_y: u32) {
        for y in 0..src.height {
            let ty = dst_y + y;
            if ty >= self.height {
                break;
            }
            for x in 0..src.width {
                let tx = dst_x + x;
                if tx >= self.width {
                    break;
                }
                let si = ((y * src.width + x) * 4) as usize;
                let di = ((ty * self.width + tx) * 4) as usize;
                self.pixels[di..di + 4].copy_from_slice(&src.pixels[si..si + 4]);
            }
        }
    }
}

/// Render a [`Document`] into an antialiased [`RgbaImage`] of size `width x height`.
pub fn render_document(doc: &Document, width: u32, height: u32) -> RgbaImage {
    let ab = &doc.artboard;
    let bg = ab.background.unwrap_or(Color::TRANSPARENT);
    let mut img = RgbaImage::new(width, height, bg);

    let sx = f64::from(width) / ab.width.max(1e-6);
    let sy = f64::from(height) / ab.height.max(1e-6);
    let scale = sx.min(sy);
    let ox = (f64::from(width) - ab.width * scale) * 0.5;
    let oy = (f64::from(height) - ab.height * scale) * 0.5;

    let doc_to_px = Affine2::translate(ox, oy)
        .then(Affine2::scale(scale, scale))
        .then(ab.to_svg_transform());
    let px_to_doc_inv = Affine2::scale(1.0 / scale, 1.0 / scale).then(Affine2::translate(-ox, -oy));

    for shape in &doc.shapes {
        if !shape.visible || shape.path.is_empty() {
            continue;
        }
        let px_path = shape.path.transform(doc_to_px);
        let clip_px = shape.clip_path.as_ref().map(|c| c.transform(doc_to_px));
        let mask_px = shape
            .opacity_mask
            .as_ref()
            .map(|(m, inv)| (m.transform(doc_to_px), *inv));

        for fill in shape.all_fills() {
            rasterize_filled(
                &mut img,
                &px_path,
                fill,
                shape.fill_rule,
                shape.opacity,
                shape.blend_mode,
                clip_px.as_ref(),
                mask_px.as_ref(),
                px_to_doc_inv,
            );
        }

        for st in shape.all_strokes() {
            let stroke_w_px = (st.width * scale).max(0.75);
            let aligned_path = match st.align {
                StrokeAlign::Center => px_path.clone(),
                StrokeAlign::Inside => offset_curve(
                    &px_path,
                    stroke_w_px * 0.5,
                    OffsetOptions {
                        join: st.join,
                        cap: st.cap,
                        ..Default::default()
                    },
                ),
                StrokeAlign::Outside => offset_curve(
                    &px_path,
                    -stroke_w_px * 0.5,
                    OffsetOptions {
                        join: st.join,
                        cap: st.cap,
                        ..Default::default()
                    },
                ),
            };
            let stroke_outline = expand_stroke(
                &aligned_path,
                stroke_w_px,
                st.cap,
                st.join,
                st.miter_limit,
                &st.dash.iter().map(|&d| d * scale).collect::<Vec<_>>(),
            );
            rasterize_filled(
                &mut img,
                &stroke_outline,
                &st.paint,
                FillRule::NonZero,
                shape.opacity,
                shape.blend_mode,
                clip_px.as_ref(),
                mask_px.as_ref(),
                px_to_doc_inv,
            );

            // Render vector arrowheads on open subpaths
            for sp in &px_path.subpaths {
                if sp.closed || sp.segments.is_empty() {
                    continue;
                }
                if let (Some(p0), Some(seg0)) = (sp.start(), sp.segments.first()) {
                    if let Some(ah) = build_arrowhead(
                        p0,
                        -seg0.tangent(0.0),
                        st.arrow_start,
                        stroke_w_px,
                        st.arrow_scale,
                        false,
                    ) {
                        rasterize_filled(
                            &mut img,
                            &ah,
                            &st.paint,
                            FillRule::NonZero,
                            shape.opacity,
                            shape.blend_mode,
                            clip_px.as_ref(),
                            mask_px.as_ref(),
                            px_to_doc_inv,
                        );
                    }
                }
                if let (Some(p1), Some(seg1)) = (sp.end(), sp.segments.last()) {
                    if let Some(ah) = build_arrowhead(
                        p1,
                        seg1.tangent(1.0),
                        st.arrow_end,
                        stroke_w_px,
                        st.arrow_scale,
                        false,
                    ) {
                        rasterize_filled(
                            &mut img,
                            &ah,
                            &st.paint,
                            FillRule::NonZero,
                            shape.opacity,
                            shape.blend_mode,
                            clip_px.as_ref(),
                            mask_px.as_ref(),
                            px_to_doc_inv,
                        );
                    }
                }
            }
        }
    }
    img
}

/// 4x4 subpixel scanline rasterizer for closed paths with 16 blend modes & opacity masks.
#[allow(clippy::too_many_arguments)]
fn rasterize_filled(
    img: &mut RgbaImage,
    path: &Path2D,
    paint: &Paint,
    rule: FillRule,
    opacity: f64,
    mode: BlendMode,
    clip: Option<&Path2D>,
    opacity_mask: Option<&(Path2D, bool)>,
    px_to_doc: Affine2,
) {
    const SS: usize = 4;
    let mut edges: Vec<(Vec2, Vec2, i32)> = Vec::new();
    let bb = path.bbox();
    if bb.is_empty() {
        return;
    }
    for sp in &path.subpaths {
        if !sp.closed {
            continue;
        }
        let pts = sp.flatten(0.25);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            if (a.y - b.y).abs() < 1e-9 {
                continue;
            }
            if a.y < b.y {
                edges.push((a, b, 1));
            } else {
                edges.push((b, a, -1));
            }
        }
    }
    if edges.is_empty() {
        return;
    }

    let clip_polys: Vec<Vec<Vec2>> = clip
        .map(|c| c.subpaths.iter().map(|s| s.flatten(0.5)).collect())
        .unwrap_or_default();
    let mask_polys: Option<(Vec<Vec<Vec2>>, bool)> = opacity_mask
        .map(|(m, inv)| (m.subpaths.iter().map(|s| s.flatten(0.5)).collect(), *inv));

    let y0 = (bb.min.y.floor() as i32).max(0);
    let y1 = (bb.max.y.ceil() as i32).min(img.height as i32 - 1);
    let x0 = (bb.min.x.floor() as i32).max(0);
    let x1 = (bb.max.x.ceil() as i32).min(img.width as i32 - 1);
    if y0 > y1 || x0 > x1 {
        return;
    }

    let span_w = (x1 - x0 + 1) as usize;
    let mut cov_row = vec![0u8; span_w];
    let mut hits: Vec<(f64, i32)> = Vec::with_capacity(32);

    for py in y0..=y1 {
        cov_row.fill(0);
        for sy in 0..SS {
            let sample_y = f64::from(py) + (sy as f64 + 0.5) / (SS as f64);
            hits.clear();
            for &(a, b, dir) in &edges {
                if sample_y >= a.y && sample_y < b.y {
                    let x = a.x + (sample_y - a.y) * (b.x - a.x) / (b.y - a.y);
                    hits.push((x, dir));
                }
            }
            if hits.is_empty() {
                continue;
            }
            hits.sort_by(|u, v| u.0.total_cmp(&v.0));

            let mut winding = 0i32;
            let mut hit_idx = 0usize;
            for px in x0..=x1 {
                let mut inside_cnt = 0u8;
                for sx in 0..SS {
                    let sample_x = f64::from(px) + (sx as f64 + 0.5) / (SS as f64);
                    while hit_idx < hits.len() && hits[hit_idx].0 <= sample_x {
                        winding += hits[hit_idx].1;
                        hit_idx += 1;
                    }
                    let inside = match rule {
                        FillRule::NonZero => winding != 0,
                        FillRule::EvenOdd => (winding & 1) != 0,
                    };
                    if inside {
                        inside_cnt += 1;
                    }
                }
                cov_row[(px - x0) as usize] += inside_cnt;
            }
        }

        for px in x0..=x1 {
            let c = cov_row[(px - x0) as usize];
            if c == 0 {
                continue;
            }
            let p_px = Vec2::new(f64::from(px) + 0.5, f64::from(py) + 0.5);
            if !clip_polys.is_empty()
                && !clip_polys
                    .iter()
                    .any(|poly| clipen_topo::boolean::point_in_poly_even_odd(p_px, poly))
            {
                continue;
            }
            if let Some((mpolys, invert)) = &mask_polys {
                let in_mask = mpolys
                    .iter()
                    .any(|poly| clipen_topo::boolean::point_in_poly_even_odd(p_px, poly));
                if in_mask == *invert {
                    continue;
                }
            }
            let cov = (f64::from(c) / ((SS * SS) as f64)) * opacity;
            let color = paint.sample_at(px_to_doc.apply(p_px));
            img.blend_pixel_mode(px, py, color, cov, mode);
        }
    }
}
