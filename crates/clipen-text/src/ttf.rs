//! Pure-Rust minimal TrueType (`.ttf`) outline extractor (`head`, `maxp`, `cmap`, `loca`, `glyf`, `hmtx`).
//! Extracts exact quadratic Bezier glyph outlines directly into [`clipen_geom::Path2D`] with zero external deps.

use std::collections::BTreeMap;
use std::fmt;

use clipen_geom::{LineSeg, Path2D, QuadBez, Segment, Subpath, Vec2};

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

/// Parsed minimal TrueType font capable of extracting exact vector glyph outlines.
#[derive(Debug, Clone)]
pub struct TtfFont {
    data: Vec<u8>,
    units_per_em: f64,
    index_to_loc_format: i16,
    num_hmetrics: usize,
    tables: BTreeMap<[u8; 4], (usize, usize)>,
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

        Ok(Self {
            data,
            units_per_em: units_per_em.max(1.0),
            index_to_loc_format,
            num_hmetrics,
            tables,
        })
    }

    /// Measure the horizontal advance width of a string at `size` + `tracking`.
    pub fn measure_width(&self, text: &str, size: f64, tracking: f64) -> f64 {
        let scale = size / self.units_per_em;
        let mut w = 0.0;
        let mut count = 0usize;
        for ch in text.chars() {
            if let Ok(gid) = self.lookup_glyph_id(ch as u32) {
                if let Ok(adv) = self.advance_width(gid) {
                    w += adv * scale;
                    count += 1;
                }
            }
        }
        if count > 1 {
            w += tracking * ((count - 1) as f64);
        }
        w
    }

    /// Layout a string into exact TrueType quadratic Bezier outlines at `origin` with cap `size`.
    pub fn layout_text(&self, text: &str, origin: Vec2, size: f64, tracking: f64) -> Result<Path2D, TtfError> {
        let scale = size / self.units_per_em;
        let mut pen_x = origin.x;
        let mut out = Path2D::default();
        for ch in text.chars() {
            let gid = self.lookup_glyph_id(ch as u32)?;
            if let Some(glyph) = self.extract_glyph(gid, Vec2::new(pen_x, origin.y), scale)? {
                out.extend(glyph);
            }
            let adv = self.advance_width(gid)? * scale;
            pen_x += adv + tracking;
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
