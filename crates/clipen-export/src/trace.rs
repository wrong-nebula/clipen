//! Pure-Rust zero-dependency PNG decoder and raster-to-vector Bezier tracer (`clipen trace`).
//! Decodes 8-bit PNGs (Gray, RGB, Indexed PLTE, GrayAlpha, RGBA, all 5 scanline filters) via
//! our built-in RFC 1950/1951 `inflate_zlib`, quantizes foreground colors, extracts closed loops
//! with marching squares, simplifies via Ramer-Douglas-Peucker, and fits corner-preserving cubics.

use std::collections::BTreeMap;
use std::fmt;

use clipen_geom::{CubicBez, LineSeg, Path2D, Segment, Subpath, Vec2};
use clipen_scene::{Artboard, Color, Document, Paint, Shape, Units};

use crate::inflate::inflate_zlib;

/// Options controlling PNG raster-to-vector tracing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TraceOptions {
    /// Maximum number of quantized foreground vector color layers (`1..=16`).
    pub colors: usize,
    /// Ramer-Douglas-Peucker simplification tolerance in source pixels.
    pub tol: f64,
    /// Minimum contour area (in squared pixels) to retain (filters 1-2px speckles).
    pub min_area: f64,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            colors: 4,
            tol: 1.4,
            min_area: 12.0,
        }
    }
}

/// Errors returned while decoding or tracing a PNG image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    NotPng,
    UnsupportedFormat(&'static str),
    DecompressFailed(&'static str),
    EmptyImage,
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPng => f.write_str("input is not a valid PNG file"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported PNG format: {msg}"),
            Self::DecompressFailed(msg) => write!(f, "PNG inflate error: {msg}"),
            Self::EmptyImage => f.write_str("PNG image has zero dimensions"),
        }
    }
}

impl std::error::Error for TraceError {}

/// Decoded RGBA8 bitmap.
#[derive(Debug, Clone)]
pub struct DecodedPng {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Decode an 8-bit non-interlaced PNG buffer into RGBA8 pixels using zero external dependencies.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedPng, TraceError> {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 33 || bytes[..8] != SIG {
        return Err(TraceError::NotPng);
    }

    let mut width = 0usize;
    let mut height = 0usize;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();

    let mut pos = 8usize;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let ctype = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(len);
        if data_end + 4 > bytes.len() {
            break;
        }
        let chunk = &bytes[data_start..data_end];
        match ctype {
            b"IHDR" if chunk.len() >= 13 => {
                width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
                height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
                bit_depth = chunk[8];
                color_type = chunk[9];
                interlace = chunk[12];
            }
            b"PLTE" => {
                for rgb in chunk.chunks_exact(3) {
                    palette.push([rgb[0], rgb[1], rgb[2]]);
                }
            }
            b"tRNS" => {
                trns.extend_from_slice(chunk);
            }
            b"IDAT" => {
                idat.extend_from_slice(chunk);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = data_end + 4;
    }

    if width == 0 || height == 0 {
        return Err(TraceError::EmptyImage);
    }
    if bit_depth != 8 {
        return Err(TraceError::UnsupportedFormat("only 8-bit PNG channels supported"));
    }
    if interlace != 0 {
        return Err(TraceError::UnsupportedFormat("Adam7 interlaced PNG not supported"));
    }
    let bpp: usize = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(TraceError::UnsupportedFormat("unknown color type")),
    };

    let raw = inflate_zlib(&idat).map_err(TraceError::DecompressFailed)?;
    let stride = width * bpp;
    if raw.len() < height * (stride + 1) {
        return Err(TraceError::DecompressFailed("truncated decompressed PNG scanlines"));
    }

    let mut recon = vec![0u8; height * stride];
    for y in 0..height {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
        let row_off = y * stride;
        for x in 0..stride {
            let a = if x >= bpp { recon[row_off + x - bpp] } else { 0 };
            let b = if y > 0 { recon[row_off - stride + x] } else { 0 };
            let c = if x >= bpp && y > 0 {
                recon[row_off - stride + x - bpp]
            } else {
                0
            };
            let v = match filter {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => src[x].wrapping_add(paeth_predictor(a, b, c)),
                _ => return Err(TraceError::UnsupportedFormat("invalid PNG scanline filter")),
            };
            recon[row_off + x] = v;
        }
    }

    let mut rgba = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let s = y * stride + x * bpp;
            let d = (y * width + x) * 4;
            match color_type {
                0 => {
                    let g = recon[s];
                    rgba[d..d + 4].copy_from_slice(&[g, g, g, 255]);
                }
                2 => {
                    rgba[d..d + 4].copy_from_slice(&[recon[s], recon[s + 1], recon[s + 2], 255]);
                }
                3 => {
                    let idx = usize::from(recon[s]);
                    let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    let a = trns.get(idx).copied().unwrap_or(255);
                    rgba[d..d + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
                }
                4 => {
                    let g = recon[s];
                    rgba[d..d + 4].copy_from_slice(&[g, g, g, recon[s + 1]]);
                }
                6 => {
                    rgba[d..d + 4].copy_from_slice(&recon[s..s + 4]);
                }
                _ => {}
            }
        }
    }

    Ok(DecodedPng {
        width,
        height,
        pixels: rgba,
    })
}

/// Trace a PNG buffer into a clean multi-layer vector [`Document`] with closed Bezier shapes.
pub fn trace_png(bytes: &[u8], opts: TraceOptions) -> Result<Document, TraceError> {
    let img = decode_png(bytes)?;
    let orig_w = img.width;
    let orig_h = img.height;

    // Downsample large images to <= 256px max dimension for fast, smooth tracing
    let max_dim = orig_w.max(orig_h);
    let ds = if max_dim > 256 {
        (max_dim as f64 / 256.0).ceil() as usize
    } else {
        1
    };
    let w = (orig_w / ds).max(1);
    let h = (orig_h / ds).max(1);
    let scale_x = (orig_w as f64) / (w as f64);
    let scale_y = (orig_h as f64) / (h as f64);

    let mut grid = vec![[0u8; 4]; w * h];
    for y in 0..h {
        let sy = (y * ds + ds / 2).min(orig_h - 1);
        for x in 0..w {
            let sx = (x * ds + ds / 2).min(orig_w - 1);
            let o = (sy * orig_w + sx) * 4;
            grid[y * w + x] = [
                img.pixels[o],
                img.pixels[o + 1],
                img.pixels[o + 2],
                img.pixels[o + 3],
            ];
        }
    }

    // Detect background from border pixels (transparent or dominant border color)
    let bg_color = detect_background(&grid, w, h);

    // Collect foreground pixels
    let mut fg_mask = vec![false; w * h];
    let mut fg_samples: Vec<[f64; 3]> = Vec::new();
    for (i, p) in grid.iter().enumerate() {
        if p[3] < 128 {
            continue;
        }
        if let Some(bg) = bg_color {
            if rgb_dist_sq(*p, bg) < 22.0 * 22.0 {
                continue;
            }
        }
        fg_mask[i] = true;
        fg_samples.push([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]);
    }

    let mut doc = Document {
        artboard: Artboard {
            width: orig_w as f64,
            height: orig_h as f64,
            units: Units::Px,
            bleed: 0.0,
            background: bg_color.map(|b| Color::from_u8(b[0], b[1], b[2], 255)),
            ..Artboard::default()
        },
        ..Document::default()
    };

    if fg_samples.is_empty() {
        return Ok(doc);
    }

    let k = opts.colors.clamp(1, 16);
    let centroids = quantize_colors(&fg_samples, k);

    // Assign each foreground pixel to its nearest centroid
    let mut labels = vec![usize::MAX; w * h];
    let mut counts = vec![0usize; centroids.len()];
    for i in 0..(w * h) {
        if !fg_mask[i] {
            continue;
        }
        let p = [
            f64::from(grid[i][0]),
            f64::from(grid[i][1]),
            f64::from(grid[i][2]),
        ];
        let mut best = 0usize;
        let mut best_d = f64::INFINITY;
        for (ci, c) in centroids.iter().enumerate() {
            let d = (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2);
            if d < best_d {
                best_d = d;
                best = ci;
            }
        }
        labels[i] = best;
        counts[best] += 1;
    }

    // Emit largest color layers first so smaller foreground accents stack on top
    let mut order: Vec<usize> = (0..centroids.len()).filter(|&ci| counts[ci] > 0).collect();
    order.sort_by(|&a, &b| counts[b].cmp(&counts[a]));

    let simp_tol = (opts.tol / scale_x.max(scale_y)).max(0.35);
    let min_grid_area = opts.min_area / (scale_x * scale_y);

    for (layer_idx, ci) in order.into_iter().enumerate() {
        let mut mask = vec![false; w * h];
        for i in 0..(w * h) {
            mask[i] = labels[i] == ci;
        }
        let loops = marching_squares_loops(&mask, w, h);
        let mut subpaths = Vec::new();
        for poly in loops {
            let area = poly_signed_area(&poly).abs();
            if area < min_grid_area || poly.len() < 3 {
                continue;
            }
            let simplified = rdp_closed(&poly, simp_tol);
            if simplified.len() < 3 {
                continue;
            }
            let scaled: Vec<Vec2> = simplified
                .into_iter()
                .map(|p| Vec2::new(p.x * scale_x, p.y * scale_y))
                .collect();
            if let Some(sp) = fit_smooth_closed_subpath(&scaled) {
                subpaths.push(sp);
            }
        }
        if subpaths.is_empty() {
            continue;
        }
        let c = centroids[ci];
        let col = Color::from_u8(
            c[0].round().clamp(0.0, 255.0) as u8,
            c[1].round().clamp(0.0, 255.0) as u8,
            c[2].round().clamp(0.0, 255.0) as u8,
            255,
        );
        let mut shape = Shape::new(format!("trace_{}", layer_idx + 1), Path2D::new(subpaths));
        shape.fill = Paint::Solid(col);
        shape.stroke = None;
        doc.shapes.push(shape);
    }

    let _ = doc.repair();
    Ok(doc)
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let a = i32::from(a);
    let b = i32::from(b);
    let c = i32::from(c);
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn rgb_dist_sq(a: [u8; 4], b: [u8; 3]) -> f64 {
    let dr = f64::from(a[0]) - f64::from(b[0]);
    let dg = f64::from(a[1]) - f64::from(b[1]);
    let db = f64::from(a[2]) - f64::from(b[2]);
    dr * dr + dg * dg + db * db
}

fn detect_background(grid: &[[u8; 4]], w: usize, h: usize) -> Option<[u8; 3]> {
    let mut transparent = 0usize;
    let mut border_total = 0usize;
    let mut hist: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    let mut visit = |p: [u8; 4]| {
        border_total += 1;
        if p[3] < 128 {
            transparent += 1;
        } else {
            // Quantize to 16-level buckets to ignore anti-aliased edge noise
            let key = [p[0] & 0xF0, p[1] & 0xF0, p[2] & 0xF0];
            *hist.entry(key).or_insert(0) += 1;
        }
    };
    for x in 0..w {
        visit(grid[x]);
        visit(grid[(h - 1) * w + x]);
    }
    for y in 1..h.saturating_sub(1) {
        visit(grid[y * w]);
        visit(grid[y * w + (w - 1)]);
    }
    if transparent * 2 >= border_total {
        return None;
    }
    let (&best_bucket, &cnt) = hist.iter().max_by_key(|(_, &v)| v)?;
    if cnt * 3 < border_total {
        return None;
    }
    // Average exact border pixels matching best_bucket
    let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
    for x in 0..w {
        for p in [grid[x], grid[(h - 1) * w + x]] {
            if p[3] >= 128 && [p[0] & 0xF0, p[1] & 0xF0, p[2] & 0xF0] == best_bucket {
                sr += u64::from(p[0]);
                sg += u64::from(p[1]);
                sb += u64::from(p[2]);
                n += 1;
            }
        }
    }
    Some(
        sr.checked_div(n).map_or(best_bucket, |r| {
            [
                r as u8,
                sg.checked_div(n).unwrap_or(0) as u8,
                sb.checked_div(n).unwrap_or(0) as u8,
            ]
        }),
    )
}

fn quantize_colors(samples: &[[f64; 3]], k: usize) -> Vec<[f64; 3]> {
    if samples.is_empty() {
        return Vec::new();
    }
    // Deterministic farthest-point seeding (k-means++ deterministic variant)
    let mut centroids = vec![samples[0]];
    while centroids.len() < k {
        let mut best_sample = None;
        let mut best_dist = 28.0 * 28.0; // don't split nearly identical flat colors
        for s in samples {
            let min_d = centroids
                .iter()
                .map(|c| (s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2))
                .fold(f64::INFINITY, f64::min);
            if min_d > best_dist {
                best_dist = min_d;
                best_sample = Some(*s);
            }
        }
        let Some(next) = best_sample else { break };
        centroids.push(next);
    }

    // 6 Lloyd iterations
    for _ in 0..6 {
        let mut sums = vec![[0.0; 3]; centroids.len()];
        let mut cnts = vec![0usize; centroids.len()];
        for s in samples {
            let mut best = 0usize;
            let mut best_d = f64::INFINITY;
            for (ci, c) in centroids.iter().enumerate() {
                let d = (s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2);
                if d < best_d {
                    best_d = d;
                    best = ci;
                }
            }
            sums[best][0] += s[0];
            sums[best][1] += s[1];
            sums[best][2] += s[2];
            cnts[best] += 1;
        }
        for ci in 0..centroids.len() {
            if cnts[ci] > 0 {
                let inv = 1.0 / (cnts[ci] as f64);
                centroids[ci] = [sums[ci][0] * inv, sums[ci][1] * inv, sums[ci][2] * inv];
            }
        }
    }
    centroids
}

/// Marching squares over pixel-center grid padded with 1 false cell on all sides.
/// Returns closed polygon vertex loops in pixel coordinates.
fn marching_squares_loops(mask: &[bool], w: usize, h: usize) -> Vec<Vec<Vec2>> {
    let sample = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            false
        } else {
            mask[(y as usize) * w + (x as usize)]
        }
    };

    // Integer half-grid keys (2*x, 2*y) so endpoints match exactly without floating drift
    let mut adj: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
    let mut add_edge = |a: (i32, i32), b: (i32, i32)| {
        if a != b {
            adj.entry(a).or_default().push(b);
        }
    };

    for cy in -1..(h as isize) {
        for cx in -1..(w as isize) {
            let tl = sample(cx, cy);
            let tr = sample(cx + 1, cy);
            let br = sample(cx + 1, cy + 1);
            let bl = sample(cx, cy + 1);
            let code = (u8::from(tl) << 3)
                | (u8::from(tr) << 2)
                | (u8::from(br) << 1)
                | u8::from(bl);
            if code == 0 || code == 15 {
                continue;
            }
            // Cell spans [cx+0.5, cx+1.5] x [cy+0.5, cy+1.5] -> doubled integer coords:
            let x2 = (cx as i32) * 2 + 1;
            let y2 = (cy as i32) * 2 + 1;
            let top = (x2 + 1, y2);
            let right = (x2 + 2, y2 + 1);
            let bot = (x2 + 1, y2 + 2);
            let left = (x2, y2 + 1);

            match code {
                1 => add_edge(left, bot),
                2 => add_edge(bot, right),
                3 => add_edge(left, right),
                4 => add_edge(right, top),
                5 => {
                    add_edge(left, top);
                    add_edge(right, bot);
                }
                6 => add_edge(bot, top),
                7 => add_edge(left, top),
                8 => add_edge(top, left),
                9 => add_edge(top, bot),
                10 => {
                    add_edge(top, right);
                    add_edge(bot, left);
                }
                11 => add_edge(top, right),
                12 => add_edge(right, left),
                13 => add_edge(right, bot),
                14 => add_edge(bot, left),
                _ => {}
            }
        }
    }

    let mut loops = Vec::new();
    while let Some((&start, _)) = adj.iter().find(|(_, v)| !v.is_empty()) {
        let mut pts = Vec::new();
        let mut cur = start;
        loop {
            pts.push(Vec2::new(f64::from(cur.0) * 0.5, f64::from(cur.1) * 0.5));
            let next = adj.get_mut(&cur).and_then(Vec::pop);
            match next {
                Some(n) if n == start => break,
                Some(n) => cur = n,
                None => break,
            }
            if pts.len() > 100_000 {
                break;
            }
        }
        if pts.len() >= 3 {
            loops.push(pts);
        }
    }
    loops
}

fn poly_signed_area(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        s += a.x * b.y - b.x * a.y;
    }
    s * 0.5
}

fn rdp_closed(pts: &[Vec2], tol: f64) -> Vec<Vec2> {
    let n = pts.len();
    if n <= 4 {
        return pts.to_vec();
    }
    // Split at the two farthest vertices to avoid arbitrary seam artifacts
    let mut split = n / 2;
    let mut max_d = 0.0;
    for (i, &p) in pts.iter().enumerate().skip(1) {
        let d = (p - pts[0]).length_sq();
        if d > max_d {
            max_d = d;
            split = i;
        }
    }
    let mut first = rdp_open(&pts[..=split], tol);
    let mut second_in = Vec::with_capacity(n - split + 1);
    second_in.extend_from_slice(&pts[split..]);
    second_in.push(pts[0]);
    let second = rdp_open(&second_in, tol);
    first.pop();
    first.extend(second.into_iter().take_while(|_| true));
    if first.len() > 1 && first.first() == first.last() {
        first.pop();
    }
    first
}

fn rdp_open(pts: &[Vec2], tol: f64) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let a = pts[0];
    let b = *pts.last().unwrap();
    let ab = b - a;
    let ab_len_sq = ab.length_sq();
    let mut max_idx = 0usize;
    let mut max_dist = 0.0;
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let dist = if ab_len_sq < 1e-12 {
            (p - a).length()
        } else {
            let t = ((p - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0);
            (p - (a + ab * t)).length()
        };
        if dist > max_dist {
            max_dist = dist;
            max_idx = i;
        }
    }
    if max_dist > tol {
        let mut left = rdp_open(&pts[..=max_idx], tol);
        let right = rdp_open(&pts[max_idx..], tol);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

/// Fit a corner-preserving closed subpath (lines at sharp corners > 52 deg, smooth Catmull-Rom cubics elsewhere).
fn fit_smooth_closed_subpath(pts: &[Vec2]) -> Option<Subpath> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let sharp_cos = (52.0_f64).to_radians().cos();
    let mut is_corner = vec![false; n];
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let cur = pts[i];
        let next = pts[(i + 1) % n];
        let d0 = (cur - prev).normalized();
        let d1 = (next - cur).normalized();
        if d0.dot(d1) < sharp_cos {
            is_corner[i] = true;
        }
    }

    let mut segs = Vec::with_capacity(n);
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let p3 = pts[(i + 2) % n];
        let chord_len = (p2 - p1).length();
        if chord_len < 1e-6 {
            continue;
        }
        if is_corner[i] && is_corner[(i + 1) % n] {
            segs.push(Segment::Line(LineSeg::new(p1, p2)));
        } else {
            let max_h = chord_len * 0.28;
            let clamp_h = |v: Vec2| {
                let l = v.length();
                if l > max_h && l > 1e-9 {
                    v * (max_h / l)
                } else {
                    v
                }
            };
            let t1 = if is_corner[i] {
                (p2 - p1) * 0.25
            } else {
                clamp_h((p2 - p0) * (1.0 / 6.0))
            };
            let t2 = if is_corner[(i + 1) % n] {
                (p2 - p1) * 0.25
            } else {
                clamp_h((p3 - p1) * (1.0 / 6.0))
            };
            segs.push(Segment::Cubic(CubicBez::new(p1, p1 + t1, p2 - t2, p2)));
        }
    }
    if segs.is_empty() {
        None
    } else {
        Some(Subpath::new(segs, true))
    }
}
