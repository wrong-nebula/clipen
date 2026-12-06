//! Pure-Rust minimal TrueType (`.ttf`) outline extractor (`head`, `maxp`, `cmap`, `loca`, `glyf`, `hmtx`, `kern`).
//! Extracts exact quadratic Bezier glyph outlines directly into [`clipen_geom::Path2D`] with zero external deps.

use std::collections::BTreeMap;
use std::fmt;

use clipen_geom::{Affine2, LineSeg, Path2D, QuadBez, Segment, Subpath, Vec2};

/// Errors when parsing a `.ttf` font buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtfError {
    InvalidHeader,
    MissingTable(&'static str),
    UnsupportedFormat,
}

impl fmt::Display for TtfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => f.write_str("invalid TrueType header"),
            Self::MissingTable(t) => write!(f, "missing TrueType table: {t}"),
            Self::UnsupportedFormat => f.write_str("unsupported TrueType cmap/glyf format"),
        }
    }
}

impl std::error::Error for TtfError {}

/// Parsed minimal TrueType font capable of extracting exact vector glyph outlines with pair kerning.
#[derive(Debug, Clone)]
pub struct TtfFont {
    data: Vec<u8>,
    units_per_em: f64,
    index_to_loc_format: i16,
    num_hmetrics: usize,
    tables: BTreeMap<[u8; 4], (usize, usize)>,
    kern_pairs: BTreeMap<(u16, u16), i16>,
}

impl TtfFont {
    pub fn parse(data: Vec<u8>) -> Result<Self, TtfError> {
        if data.len() < 12 {
            return Err(TtfError::InvalidHeader);
        }
        let num_tables = read_u16(&data, 4)? as usize;
        let mut tables = BTreeMap::new();
        for i in 0..num_tables {
            let off = 12 + i * 16;
            if off + 16 > data.len() {
                return Err(TtfError::InvalidHeader);
            }
            let tag = [data[off], data[off + 1], data[off + 2], data[off + 3]];
            let t_off = read_u32(&data, off + 8)? as usize;
            let t_len = read_u32(&data, off + 12)? as usize;
            if t_off + t_len <= data.len() {
                tables.insert(tag, (t_off, t_len));
            }
        }
        let &(head_off, _) = tables.get(b"head").ok_or(TtfError::MissingTable("head"))?;
        let units_per_em = f64::from(read_u16(&data, head_off + 18)?);
        let index_to_loc_format = read_i16(&data, head_off + 50)?;
        let &(hhea_off, _) = tables.get(b"hhea").ok_or(TtfError::MissingTable("hhea"))?;
        let num_hmetrics = read_u16(&data, hhea_off + 34)? as usize;
        let kern_pairs = tables
            .get(b"kern")
            .map(|&(off, len)| parse_kern_table(&data, off, len))
            .unwrap_or_default();

        Ok(Self {
            data,
            units_per_em: units_per_em.max(1.0),
            index_to_loc_format,
            num_hmetrics,
            tables,
            kern_pairs,
        })
    }

    /// Return horizontal kerning adjustment in font units for `(left_gid, right_gid)`.
    pub fn kerning(&self, left_gid: u16, right_gid: u16) -> f64 {
        f64::from(self.kern_pairs.get(&(left_gid, right_gid)).copied().unwrap_or(0))
    }

    /// Number of parsed kerning pairs from the TrueType `kern` table.
    pub fn kern_pair_count(&self) -> usize {
        self.kern_pairs.len()
    }

    /// Measure the horizontal advance width of a string at `size` + `tracking` (including pair kerning).
    pub fn measure_width(&self, text: &str, size: f64, tracking: f64) -> f64 {
        let scale = size / self.units_per_em;
        let mut w = 0.0;
        let mut count = 0usize;
        let mut prev_gid: Option<u16> = None;
        for ch in text.chars() {
            if let Ok(gid) = self.lookup_glyph_id(ch as u32) {
                if let Some(pg) = prev_gid {
                    w += self.kerning(pg, gid) * scale;
                }
                if let Ok(adv) = self.advance_width(gid) {
                    w += adv * scale;
                    count += 1;
                }
                prev_gid = Some(gid);
            }
        }
        if count > 1 {
            w += tracking * ((count - 1) as f64);
        }
        w
    }

    /// Layout a string into exact TrueType quadratic Bezier outlines at `origin` with cap `size`
    /// and automatic `kern`-table pair kerning.
    pub fn layout_text(&self, text: &str, origin: Vec2, size: f64, tracking: f64) -> Result<Path2D, TtfError> {
        let scale = size / self.units_per_em;
        let mut pen_x = origin.x;
        let mut out = Path2D::default();
        let mut prev_gid: Option<u16> = None;
        for ch in text.chars() {
            let gid = self.lookup_glyph_id(ch as u32)?;
            if let Some(pg) = prev_gid {
                pen_x += self.kerning(pg, gid) * scale;
            }
            if let Some(glyph) = self.extract_glyph(gid, Vec2::new(pen_x, origin.y), scale)? {
                out.extend(glyph);
            }
            let adv = self.advance_width(gid)? * scale;
            pen_x += adv + tracking;
            prev_gid = Some(gid);
        }
        Ok(out)
    }

    /// Layout TrueType glyph outlines along a guide curve with pair kerning.
    /// When `rigid` is true, each glyph rotates rigidly to the curve tangent at its midpoint;
    /// when false, every vertex is mapped smoothly along the curve arc-length normal frame.
    pub fn layout_text_on_path(
        &self,
        text: &str,
        curve: &Path2D,
        size: f64,
        tracking: f64,
        rigid: bool,
    ) -> Result<Path2D, TtfError> {
        let Some(sp) = curve.subpaths.first() else {
            return Ok(Path2D::default());
        };
        let pts = sp.flatten(0.25);
        if pts.len() < 2 {
            return Ok(Path2D::default());
        }
        let mut cum = Vec::with_capacity(pts.len());
        cum.push(0.0);
        for i in 1..pts.len() {
            cum.push(cum[i - 1] + (pts[i] - pts[i - 1]).length());
        }
        let total_len = *cum.last().unwrap_or(&0.0);
        if total_len < 1e-6 {
            return Ok(Path2D::default());
        }
        let sample_frame = |s: f64| -> (Vec2, Vec2) {
            let s = s.clamp(0.0, total_len);
            let idx = cum
                .partition_point(|&v| v < s)
                .saturating_sub(1)
                .min(pts.len() - 2);
            let seg_len = (cum[idx + 1] - cum[idx]).max(1e-9);
            let t = (s - cum[idx]) / seg_len;
            let pos = pts[idx].lerp(pts[idx + 1], t);
            let tan = (pts[idx + 1] - pts[idx]).normalized();
            (pos, tan)
        };

        let scale = size / self.units_per_em;
        let mut s_cursor = 0.0;
        let mut prev_gid: Option<u16> = None;
        let mut out = Path2D::default();

        for ch in text.chars() {
            let gid = self.lookup_glyph_id(ch as u32)?;
            if let Some(pg) = prev_gid {
                s_cursor += self.kerning(pg, gid) * scale;
            }
            let adv = self.advance_width(gid)? * scale;
            if let Some(glyph) = self.extract_glyph(gid, Vec2::ZERO, scale)? {
                if rigid {
                    let mid_s = s_cursor + adv * 0.5;
                    let (pos, tan) = sample_frame(mid_s);
                    let angle = tan.y.atan2(tan.x);
                    let xf = Affine2::translate(pos.x, pos.y)
                        .then(Affine2::rotate(angle))
                        .then(Affine2::translate(-adv * 0.5, 0.0));
                    out.extend(glyph.transform(xf));
                } else {
                    for gsp in &glyph.subpaths {
                        let flat = gsp.flatten(0.15);
                        if flat.len() < 2 {
                            continue;
                        }
                        let mapped: Vec<Vec2> = flat
                            .iter()
                            .map(|p| {
                                let (pos, tan) = sample_frame(s_cursor + p.x);
                                let normal = Vec2::new(-tan.y, tan.x);
                                pos + normal * p.y
                            })
                            .collect();
                        let mut segs = Vec::with_capacity(mapped.len());
                        for w in mapped.windows(2) {
                            segs.push(Segment::Line(LineSeg::new(w[0], w[1])));
                        }
                        if gsp.closed {
                            if let (Some(&last), Some(&first)) = (mapped.last(), mapped.first()) {
                                if (last - first).length() > 1e-6 {
                                    segs.push(Segment::Line(LineSeg::new(last, first)));
                                }
                            }
                        }
                        out.subpaths.push(Subpath::new(segs, gsp.closed));
                    }
                }
            }
            s_cursor += adv + tracking;
            prev_gid = Some(gid);
        }
        Ok(out)
    }

    /// Layout a single line with alignment (`left`, `center`, `right`).
    pub fn layout_text_aligned(
        &self,
        text: &str,
        origin: Vec2,
        size: f64,
        tracking: f64,
        align: crate::TextAlign,
    ) -> Result<Path2D, TtfError> {
        let w = self.measure_width(text, size, tracking);
        let dx = match align {
            crate::TextAlign::Left => 0.0,
            crate::TextAlign::Center => -w * 0.5,
            crate::TextAlign::Right => -w,
        };
        self.layout_text(text, Vec2::new(origin.x + dx, origin.y), size, tracking)
    }

    fn advance_width(&self, gid: u16) -> Result<f64, TtfError> {
        let &(hmtx_off, _) = self.tables.get(b"hmtx").ok_or(TtfError::MissingTable("hmtx"))?;
        let idx = (gid as usize).min(self.num_hmetrics.saturating_sub(1));
        Ok(f64::from(read_u16(&self.data, hmtx_off + idx * 4)?))
    }

    fn lookup_glyph_id(&self, codepoint: u32) -> Result<u16, TtfError> {
        let &(cmap_off, _) = self.tables.get(b"cmap").ok_or(TtfError::MissingTable("cmap"))?;
        let num_sub = read_u16(&self.data, cmap_off + 2)? as usize;
        for i in 0..num_sub {
            let rec = cmap_off + 4 + i * 8;
            let sub_off = cmap_off + read_u32(&self.data, rec + 4)? as usize;
            let fmt = read_u16(&self.data, sub_off)?;
            if fmt == 4 && codepoint <= 0xFFFF {
                let cp = codepoint as u16;
                let seg_count = (read_u16(&self.data, sub_off + 6)? / 2) as usize;
                let end_off = sub_off + 14;
                let start_off = end_off + seg_count * 2 + 2;
                let delta_off = start_off + seg_count * 2;
                let range_off = delta_off + seg_count * 2;
                for s in 0..seg_count {
                    let end_code = read_u16(&self.data, end_off + s * 2)?;
                    let start_code = read_u16(&self.data, start_off + s * 2)?;
                    if cp >= start_code && cp <= end_code {
                        let id_delta = read_i16(&self.data, delta_off + s * 2)?;
                        let id_ro = read_u16(&self.data, range_off + s * 2)? as usize;
                        if id_ro == 0 {
                            return Ok(((i32::from(cp) + i32::from(id_delta)) & 0xFFFF) as u16);
                        }
                        let addr = range_off + s * 2 + id_ro + usize::from(cp - start_code) * 2;
                        let g = read_u16(&self.data, addr)?;
                        return Ok(if g == 0 {
                            0
                        } else {
                            ((i32::from(g) + i32::from(id_delta)) & 0xFFFF) as u16
                        });
                    }
                }
            }
        }
        Ok(0)
    }

    fn extract_glyph(&self, gid: u16, origin: Vec2, scale: f64) -> Result<Option<Path2D>, TtfError> {
        let &(loca_off, _) = self.tables.get(b"loca").ok_or(TtfError::MissingTable("loca"))?;
        let &(glyf_off, _) = self.tables.get(b"glyf").ok_or(TtfError::MissingTable("glyf"))?;
        let (g0, g1) = if self.index_to_loc_format == 0 {
            let a = usize::from(read_u16(&self.data, loca_off + usize::from(gid) * 2)?) * 2;
            let b = usize::from(read_u16(&self.data, loca_off + (usize::from(gid) + 1) * 2)?) * 2;
            (a, b)
        } else {
            let a = read_u32(&self.data, loca_off + usize::from(gid) * 4)? as usize;
            let b = read_u32(&self.data, loca_off + (usize::from(gid) + 1) * 4)? as usize;
            (a, b)
        };
        if g1 <= g0 {
            return Ok(None);
        }
        let off = glyf_off + g0;
        let num_contours = read_i16(&self.data, off)?;
        if num_contours <= 0 {
            return Ok(None);
        }
        let nc = num_contours as usize;
        let mut end_pts = Vec::with_capacity(nc);
        for i in 0..nc {
            end_pts.push(read_u16(&self.data, off + 10 + i * 2)? as usize);
        }
        let total_pts = end_pts.last().copied().unwrap_or(0) + 1;
        let instr_len = read_u16(&self.data, off + 10 + nc * 2)? as usize;
        let mut cursor = off + 12 + nc * 2 + instr_len;

        // Decode flags
        let mut flags = Vec::with_capacity(total_pts);
        while flags.len() < total_pts && cursor < self.data.len() {
            let fl = self.data[cursor];
            cursor += 1;
            flags.push(fl);
            if fl & 8 != 0 && cursor < self.data.len() {
                let rep = usize::from(self.data[cursor]);
                cursor += 1;
                for _ in 0..rep {
                    flags.push(fl);
                }
            }
        }
        // Decode x coords
        let mut xs = vec![0i32; total_pts];
        let mut acc = 0i32;
        for (i, &fl) in flags.iter().enumerate() {
            let dx = if fl & 2 != 0 {
                let v = i32::from(*self.data.get(cursor).ok_or(TtfError::InvalidHeader)?);
                cursor += 1;
                if fl & 16 != 0 { v } else { -v }
            } else if fl & 16 != 0 {
                0
            } else {
                let v = i32::from(read_i16(&self.data, cursor)?);
                cursor += 2;
                v
            };
            acc += dx;
            xs[i] = acc;
        }
        // Decode y coords
        let mut ys = vec![0i32; total_pts];
        acc = 0;
        for (i, &fl) in flags.iter().enumerate() {
            let dy = if fl & 4 != 0 {
                let v = i32::from(*self.data.get(cursor).ok_or(TtfError::InvalidHeader)?);
                cursor += 1;
                if fl & 32 != 0 { v } else { -v }
            } else if fl & 32 != 0 {
                0
            } else {
                let v = i32::from(read_i16(&self.data, cursor)?);
                cursor += 2;
                v
            };
            acc += dy;
            ys[i] = acc;
        }

        // Convert TrueType contours (on-curve / off-curve quadratic B-splines) into Subpaths
        let mut subpaths = Vec::with_capacity(nc);
        let mut start = 0usize;
        for &end in &end_pts {
            let contour: Vec<(Vec2, bool)> = (start..=end)
                .map(|i| {
                    (
                        Vec2::new(
                            origin.x + f64::from(xs[i]) * scale,
                            origin.y - f64::from(ys[i]) * scale,
                        ),
                        flags[i] & 1 != 0,
                    )
                })
                .collect();
            start = end + 1;
            if let Some(sp) = ttf_contour_to_subpath(&contour) {
                subpaths.push(sp);
            }
        }
        Ok(Some(Path2D::new(subpaths)))
    }
}

fn ttf_contour_to_subpath(pts: &[(Vec2, bool)]) -> Option<Subpath> {
    let n = pts.len();
    if n < 2 {
        return None;
    }
    // Find starting on-curve point (or synthesize midpoint of two off-curve points)
    let (mut cur, first_idx) = if let Some(pos) = pts.iter().position(|p| p.1) {
        (pts[pos].0, pos)
    } else {
        ((pts[n - 1].0 + pts[0].0) * 0.5, 0)
    };
    let mut segs = Vec::new();
    let mut i = 1usize;
    let mut pending_ctrl: Option<Vec2> = None;
    while i <= n {
        let (p, on) = pts[(first_idx + i) % n];
        if on {
            if let Some(ctrl) = pending_ctrl.take() {
                segs.push(Segment::Quad(QuadBez::new(cur, ctrl, p)));
            } else {
                segs.push(Segment::Line(LineSeg::new(cur, p)));
            }
            cur = p;
        } else if let Some(ctrl) = pending_ctrl {
            let mid = (ctrl + p) * 0.5;
            segs.push(Segment::Quad(QuadBez::new(cur, ctrl, mid)));
            cur = mid;
            pending_ctrl = Some(p);
        } else {
            pending_ctrl = Some(p);
        }
        i += 1;
    }
    if let Some(ctrl) = pending_ctrl {
        let end_p = pts[first_idx].0;
        segs.push(Segment::Quad(QuadBez::new(cur, ctrl, end_p)));
    }
    Some(Subpath::new(segs, true))
}

fn parse_kern_table(data: &[u8], off: usize, len: usize) -> BTreeMap<(u16, u16), i16> {
    let mut pairs = BTreeMap::new();
    let end = (off + len).min(data.len());
    if end < off + 4 {
        return pairs;
    }
    let version = read_u16(data, off).unwrap_or(0);
    let (n_tables, mut cur, apple_format) = if version == 0 {
        let n = read_u16(data, off + 2).unwrap_or(0) as usize;
        (n, off + 4, false)
    } else if version == 1 && end >= off + 8 {
        let n = read_u32(data, off + 4).unwrap_or(0) as usize;
        (n, off + 8, true)
    } else {
        return pairs;
    };

    for _ in 0..n_tables {
        let (sub_len, format, horizontal, data_start) = if apple_format {
            if cur + 8 > end {
                break;
            }
            let slen = read_u32(data, cur).unwrap_or(0) as usize;
            let cov = read_u16(data, cur + 4).unwrap_or(0);
            let fmt = (cov & 0xFF) as u8;
            let horiz = (cov & 0x8000) == 0 && (cov & 0x4000) == 0;
            (slen, fmt, horiz, cur + 8)
        } else {
            if cur + 6 > end {
                break;
            }
            let slen = read_u16(data, cur + 2).unwrap_or(0) as usize;
            let cov = read_u16(data, cur + 4).unwrap_or(0);
            let fmt = (cov >> 8) as u8;
            let horiz = (cov & 1) != 0 && (cov & 2) == 0 && (cov & 4) == 0;
            (slen, fmt, horiz, cur + 6)
        };
        if sub_len == 0 || cur + sub_len > end {
            break;
        }
        if format == 0 && horizontal && data_start + 8 <= cur + sub_len {
            let n_pairs = read_u16(data, data_start).unwrap_or(0) as usize;
            let mut pcur = data_start + 8;
            for _ in 0..n_pairs {
                if pcur + 6 > cur + sub_len {
                    break;
                }
                let left = read_u16(data, pcur).unwrap_or(0);
                let right = read_u16(data, pcur + 2).unwrap_or(0);
                let value = read_i16(data, pcur + 4).unwrap_or(0);
                pairs.insert((left, right), value);
                pcur += 6;
            }
        }
        cur += sub_len;
    }
    pairs
}

fn read_u16(b: &[u8], off: usize) -> Result<u16, TtfError> {
    let slice = b.get(off..off + 2).ok_or(TtfError::InvalidHeader)?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_i16(b: &[u8], off: usize) -> Result<i16, TtfError> {
    let slice = b.get(off..off + 2).ok_or(TtfError::InvalidHeader)?;
    Ok(i16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, TtfError> {
    let slice = b.get(off..off + 4).ok_or(TtfError::InvalidHeader)?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_kern_ttf() -> Vec<u8> {
        // Minimal valid TrueType font with glyphs 0(.notdef), 1('A'), 2('V') and kern('A','V') = -150
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // indexToLocFormat = short

        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&3u16.to_be_bytes()); // numHMetrics = 3

        let mut hmtx = Vec::new();
        for adv in [500u16, 600, 600] {
            hmtx.extend_from_slice(&adv.to_be_bytes());
            hmtx.extend_from_slice(&0i16.to_be_bytes());
        }

        // cmap format 4 mapping 'A'(65)->1, 'V'(86)->2
        let mut cmap_sub = Vec::new();
        cmap_sub.extend_from_slice(&4u16.to_be_bytes()); // format
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // length placeholder
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // language
        cmap_sub.extend_from_slice(&6u16.to_be_bytes()); // segCountX2 = 3*2
        cmap_sub.extend_from_slice(&4u16.to_be_bytes()); // searchRange
        cmap_sub.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
        cmap_sub.extend_from_slice(&2u16.to_be_bytes()); // rangeShift
        for v in [65u16, 86, 0xFFFF] {
            cmap_sub.extend_from_slice(&v.to_be_bytes());
        }
        cmap_sub.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        for v in [65u16, 86, 0xFFFF] {
            cmap_sub.extend_from_slice(&v.to_be_bytes());
        }
        for v in [1i16 - 65, 2i16 - 86, 1i16] {
            cmap_sub.extend_from_slice(&v.to_be_bytes());
        }
        for _ in 0..3 {
            cmap_sub.extend_from_slice(&0u16.to_be_bytes());
        }
        let sub_len = cmap_sub.len() as u16;
        cmap_sub[2..4].copy_from_slice(&sub_len.to_be_bytes());

        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes()); // 1 subtable
        cmap.extend_from_slice(&3u16.to_be_bytes()); // platform Windows
        cmap.extend_from_slice(&1u16.to_be_bytes()); // encoding BMP
        cmap.extend_from_slice(&12u32.to_be_bytes()); // offset
        cmap.extend_from_slice(&cmap_sub);

        // Simple rectangular glyph outline (4 on-curve points)
        let mut rect_glyph = Vec::new();
        rect_glyph.extend_from_slice(&1i16.to_be_bytes()); // 1 contour
        rect_glyph.extend_from_slice(&0i16.to_be_bytes());
        rect_glyph.extend_from_slice(&0i16.to_be_bytes());
        rect_glyph.extend_from_slice(&500i16.to_be_bytes());
        rect_glyph.extend_from_slice(&700i16.to_be_bytes());
        rect_glyph.extend_from_slice(&3u16.to_be_bytes()); // endPtsOfContours[0] = 3
        rect_glyph.extend_from_slice(&0u16.to_be_bytes()); // instructionLength = 0
        rect_glyph.extend_from_slice(&[1, 1, 1, 1]); // 4 on-curve, 16-bit deltas
        for dx in [0i16, 500, 0, -500] {
            rect_glyph.extend_from_slice(&dx.to_be_bytes());
        }
        for dy in [0i16, 0, 700, 0] {
            rect_glyph.extend_from_slice(&dy.to_be_bytes());
        }
        if rect_glyph.len() % 2 != 0 {
            rect_glyph.push(0);
        }
        let glen = (rect_glyph.len() / 2) as u16;

        let mut glyf = Vec::new();
        glyf.extend_from_slice(&rect_glyph);
        glyf.extend_from_slice(&rect_glyph);

        let mut loca = Vec::new();
        for w in [0u16, 0, glen, glen * 2] {
            loca.extend_from_slice(&w.to_be_bytes());
        }

        // Windows Format 0 kern table: (1, 2) -> -150
        let mut kern = Vec::new();
        kern.extend_from_slice(&0u16.to_be_bytes()); // version 0
        kern.extend_from_slice(&1u16.to_be_bytes()); // nTables = 1
        kern.extend_from_slice(&0u16.to_be_bytes()); // subtable version
        kern.extend_from_slice(&20u16.to_be_bytes()); // subtable length = 6 + 8 + 6
        kern.extend_from_slice(&0x0001u16.to_be_bytes()); // format 0, horizontal
        kern.extend_from_slice(&1u16.to_be_bytes()); // nPairs = 1
        kern.extend_from_slice(&6u16.to_be_bytes());
        kern.extend_from_slice(&0u16.to_be_bytes());
        kern.extend_from_slice(&0u16.to_be_bytes());
        kern.extend_from_slice(&1u16.to_be_bytes()); // left = 'A'
        kern.extend_from_slice(&2u16.to_be_bytes()); // right = 'V'
        kern.extend_from_slice(&(-150i16).to_be_bytes());

        let tables: [([u8; 4], Vec<u8>); 7] = [
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"kern", kern),
            (*b"loca", loca),
        ];

        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&64u16.to_be_bytes());
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&48u16.to_be_bytes());

        let mut offset = 12 + tables.len() * 16;
        for (tag, bytes) in &tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            offset += (bytes.len() + 3) & !3;
        }
        for (_, bytes) in &tables {
            out.extend_from_slice(bytes);
            while out.len() % 4 != 0 {
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn ttf_kern_table_and_text_on_path() {
        let font = TtfFont::parse(build_synthetic_kern_ttf()).expect("parse synthetic ttf");
        assert_eq!(font.kern_pair_count(), 1);
        assert!((font.kerning(1, 2) - (-150.0)).abs() < 1e-6);

        // Unkerned "AA" = 600 + 600 = 1200 -> 120.0 at size 100; kerned "AV" = 600 - 150 + 600 = 1050 -> 105.0
        let w_aa = font.measure_width("AA", 100.0, 0.0);
        let w_av = font.measure_width("AV", 100.0, 0.0);
        assert!((w_aa - 120.0).abs() < 1e-6, "got {w_aa}");
        assert!((w_av - 105.0).abs() < 1e-6, "got {w_av}");

        let guide = Path2D::new(vec![Subpath::new(
            vec![Segment::Line(LineSeg::new(Vec2::new(0.0, 0.0), Vec2::new(200.0, 50.0)))],
            false,
        )]);
        let curved = font
            .layout_text_on_path("AV", &guide, 40.0, 0.0, true)
            .expect("layout_text_on_path ok");
        assert_eq!(curved.subpaths.len(), 2);
        assert!(curved.bbox().width() > 30.0);
    }
}
