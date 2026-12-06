//! Crisp built-in geometric/mono vector font (printable ASCII `32..=126`) with
//! stroke paths, closed outline expansion (`text_to_outlines`), and `text_on_path`.

use clipen_geom::{Affine2, LineSeg, Path2D, Segment, Subpath, Vec2};
use clipen_topo::{expand_stroke, flow, CapStyle, JoinStyle};

/// Horizontal text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Generate crisp single-stroke vector curves for `text` (ideal for technical drafting,
/// blueprints, laser engraving, and pen plotters). Coordinates are Y-down (baseline at `origin.y`).
pub fn text_strokes(
    text: &str,
    origin: Vec2,
    size: f64,
    tracking: f64,
    align: TextAlign,
) -> Path2D {
    let scale = size.max(1.0) / 10.0;
    let advance = 6.8 * scale + tracking;
    let line_height = 14.0 * scale;
    let mut subpaths = Vec::new();

    for (line_idx, line) in text.lines().enumerate() {
        let line_w = (line.chars().count() as f64) * advance;
        let x_start = match align {
            TextAlign::Left => origin.x,
            TextAlign::Center => origin.x - line_w * 0.5,
            TextAlign::Right => origin.x - line_w,
        };
        let y_base = origin.y + (line_idx as f64) * line_height;

        for (ci, ch) in line.chars().enumerate() {
            let x = x_start + (ci as f64) * advance;
            for stroke in glyph_strokes(ch) {
                let mut segs = Vec::with_capacity(stroke.len().saturating_sub(1));
                for w in stroke.windows(2) {
                    let p0 = Vec2::new(x + f64::from(w[0].0) * scale, y_base - f64::from(w[0].1) * scale);
                    let p1 = Vec2::new(x + f64::from(w[1].0) * scale, y_base - f64::from(w[1].1) * scale);
                    segs.push(Segment::Line(LineSeg::new(p0, p1)));
                }
                if !segs.is_empty() {
                    subpaths.push(Subpath::new(segs, false));
                }
            }
        }
    }
    Path2D::new(subpaths)
}

/// Convert `text` into closed filled outline paths (ready for `union`/`diff`/`fillet`/`flow`/`Forma`).
pub fn text_outlines(
    text: &str,
    origin: Vec2,
    size: f64,
    tracking: f64,
    weight: f64,
    align: TextAlign,
) -> Path2D {
    let strokes = text_strokes(text, origin, size, tracking, align);
    let w = (size * 0.12 * weight.clamp(0.3, 3.0)).max(0.2);
    expand_stroke(&strokes, w, CapStyle::Round, JoinStyle::Round, 4.0, &[])
}

/// Flow text (strokes or closed outlines) along any target curve `backbone`.
pub fn text_on_path(
    text: &str,
    backbone: &Path2D,
    size: f64,
    tracking: f64,
    outlines: bool,
    rigid: bool,
) -> Path2D {
    let raw = if outlines {
        text_outlines(text, Vec2::ZERO, size, tracking, 1.0, TextAlign::Left)
    } else {
        text_strokes(text, Vec2::ZERO, size, tracking, TextAlign::Left)
    };
    let bb = raw.bbox();
    if bb.is_empty() {
        return raw;
    }
    let base = clipen_geom::line(Vec2::new(bb.min.x, 0.0), Vec2::new(bb.max.x, 0.0));
    flow(&raw, &base, backbone, false, rigid)
}

/// Transform glyph strokes cleanly if needed.
#[allow(dead_code)]
fn _xf_keep() -> Affine2 {
    Affine2::IDENTITY
}

/// Compact geometric stroke definitions on a `0..=5` width × `0..=10` cap-height grid (y=0 baseline).
fn glyph_strokes(ch: char) -> &'static [&'static [(i8, i8)]] {
    match ch.to_ascii_uppercase() {
        'A' => &[&[(0, 0), (2, 10), (3, 10), (5, 0)], &[(1, 3), (4, 3)]],
        'B' => &[
            &[(0, 0), (0, 10), (3, 10), (5, 9), (5, 6), (3, 5), (0, 5)],
            &[(3, 5), (5, 4), (5, 1), (3, 0), (0, 0)],
        ],
        'C' => &[&[(5, 8), (4, 10), (1, 10), (0, 8), (0, 2), (1, 0), (4, 0), (5, 2)]],
        'D' => &[&[(0, 0), (0, 10), (3, 10), (5, 8), (5, 2), (3, 0), (0, 0)]],
        'E' => &[&[(5, 10), (0, 10), (0, 0), (5, 0)], &[(0, 5), (4, 5)]],
        'F' => &[&[(5, 10), (0, 10), (0, 0)], &[(0, 5), (4, 5)]],
        'G' => &[&[
            (5, 8),
            (4, 10),
            (1, 10),
            (0, 8),
            (0, 2),
            (1, 0),
            (4, 0),
            (5, 2),
            (5, 5),
            (3, 5),
        ]],
        'H' => &[&[(0, 0), (0, 10)], &[(5, 0), (5, 10)], &[(0, 5), (5, 5)]],
        'I' => &[&[(1, 10), (4, 10)], &[(2, 10), (2, 0)], &[(1, 0), (4, 0)]],
        'J' => &[&[(1, 10), (5, 10)], &[(4, 10), (4, 2), (3, 0), (1, 0), (0, 2)]],
        'K' => &[&[(0, 0), (0, 10)], &[(5, 10), (0, 4)], &[(2, 6), (5, 0)]],
        'L' => &[&[(0, 10), (0, 0), (5, 0)]],
        'M' => &[&[(0, 0), (0, 10), (2, 4), (3, 4), (5, 10), (5, 0)]],
        'N' => &[&[(0, 0), (0, 10), (5, 0), (5, 10)]],
        'O' | '0' => &[&[
            (1, 10),
            (4, 10),
            (5, 8),
            (5, 2),
            (4, 0),
            (1, 0),
            (0, 2),
            (0, 8),
            (1, 10),
        ]],
        'P' => &[&[(0, 0), (0, 10), (4, 10), (5, 9), (5, 6), (4, 5), (0, 5)]],
        'Q' => &[
            &[
                (1, 10),
                (4, 10),
                (5, 8),
                (5, 2),
                (4, 0),
                (1, 0),
                (0, 2),
                (0, 8),
                (1, 10),
            ],
            &[(3, 3), (5, -1)],
        ],
        'R' => &[
            &[(0, 0), (0, 10), (4, 10), (5, 9), (5, 6), (4, 5), (0, 5)],
            &[(3, 5), (5, 0)],
        ],
        'S' => &[&[
            (5, 8),
            (4, 10),
            (1, 10),
            (0, 8),
            (0, 6),
            (1, 5),
            (4, 5),
            (5, 4),
            (5, 1),
            (4, 0),
            (1, 0),
            (0, 2),
        ]],
        'T' => &[&[(0, 10), (5, 10)], &[(2, 10), (2, 0)]],
        'U' => &[&[(0, 10), (0, 2), (1, 0), (4, 0), (5, 2), (5, 10)]],
        'V' => &[&[(0, 10), (2, 0), (3, 0), (5, 10)]],
        'W' => &[&[(0, 10), (1, 0), (2, 5), (3, 5), (4, 0), (5, 10)]],
        'X' => &[&[(0, 10), (5, 0)], &[(5, 10), (0, 0)]],
        'Y' => &[&[(0, 10), (2, 5), (5, 10)], &[(2, 5), (2, 0)]],
        'Z' => &[&[(0, 10), (5, 10), (0, 0), (5, 0)]],
        '1' => &[&[(1, 8), (3, 10), (3, 0)], &[(1, 0), (5, 0)]],
        '2' => &[&[(0, 8), (1, 10), (4, 10), (5, 8), (5, 6), (0, 0), (5, 0)]],
        '3' => &[&[
            (0, 9),
            (1, 10),
            (4, 10),
            (5, 8),
            (5, 6),
            (3, 5),
            (5, 4),
            (5, 1),
            (4, 0),
            (1, 0),
            (0, 1),
        ]],
        '4' => &[&[(4, 0), (4, 10), (0, 3), (5, 3)]],
        '5' => &[&[(5, 10), (0, 10), (0, 6), (4, 6), (5, 4), (5, 1), (4, 0), (1, 0), (0, 1)]],
        '6' => &[&[
            (4, 10),
            (1, 10),
            (0, 8),
            (0, 1),
            (1, 0),
            (4, 0),
            (5, 1),
            (5, 4),
            (4, 5),
            (0, 5),
        ]],
        '7' => &[&[(0, 10), (5, 10), (2, 0)]],
        '8' => &[
            &[(1, 5), (0, 6), (0, 9), (1, 10), (4, 10), (5, 9), (5, 6), (4, 5), (1, 5)],
            &[(1, 5), (0, 4), (0, 1), (1, 0), (4, 0), (5, 1), (5, 4), (4, 5)],
        ],
        '9' => &[&[
            (1, 0),
            (4, 0),
            (5, 2),
            (5, 9),
            (4, 10),
            (1, 10),
            (0, 9),
            (0, 6),
            (1, 5),
            (5, 5),
        ]],
        '.' => &[&[(2, 0), (3, 0), (3, 1), (2, 1), (2, 0)]],
        ',' => &[&[(3, 1), (2, -1)]],
        ':' => &[&[(2, 7), (3, 7)], &[(2, 2), (3, 2)]],
        '-' => &[&[(1, 5), (4, 5)]],
        '_' => &[&[(0, 0), (5, 0)]],
        '+' => &[&[(0, 5), (5, 5)], &[(2, 8), (2, 2)]],
        '/' => &[&[(0, 0), (5, 10)]],
        '(' => &[&[(4, 10), (2, 8), (2, 2), (4, 0)]],
        ')' => &[&[(1, 10), (3, 8), (3, 2), (1, 0)]],
        '[' => &[&[(4, 10), (1, 10), (1, 0), (4, 0)]],
        ']' => &[&[(1, 10), (4, 10), (4, 0), (1, 0)]],
        '=' => &[&[(0, 6), (5, 6)], &[(0, 3), (5, 3)]],
        '!' => &[&[(2, 10), (2, 3)], &[(2, 1), (2, 0)]],
        '?' => &[&[(0, 8), (1, 10), (4, 10), (5, 8), (5, 6), (2, 4), (2, 3)], &[(2, 1), (2, 0)]],
        '%' => &[&[(0, 0), (5, 10)], &[(0, 9), (1, 9), (1, 8), (0, 8), (0, 9)], &[(4, 2), (5, 2), (5, 1), (4, 1), (4, 2)]],
        '°' => &[&[(1, 10), (3, 10), (3, 8), (1, 8), (1, 10)]],
        _ => &[],
    }
}

/// Multi-line word-wrapped text box using either a loaded TrueType [`crate::TtfFont`] or the
/// built-in zero-dependency geometric vector font.
#[allow(clippy::too_many_arguments)]
pub fn text_box(
    text: &str,
    origin: Vec2,
    max_width: f64,
    size: f64,
    leading: f64,
    tracking: f64,
    align: TextAlign,
    outlines: bool,
    stroke_weight: f64,
    y_down: bool,
    ttf: Option<&crate::TtfFont>,
) -> Path2D {
    let line_step = size * leading.max(0.8) * if y_down { 1.0 } else { -1.0 };
    let measure = |s: &str| -> f64 {
        if let Some(f) = ttf {
            f.measure_width(s, size, tracking)
        } else {
            let step = size * 0.72 + tracking;
            if s.is_empty() {
                0.0
            } else {
                (s.chars().count() as f64) * step - tracking
            }
        }
    };

    // Word-wrap respecting explicit newlines and max_width
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for w in words {
            let cand = if cur.is_empty() {
                w.to_owned()
            } else {
                format!("{cur} {w}")
            };
            if !cur.is_empty() && max_width > 0.0 && measure(&cand) > max_width {
                lines.push(cur);
                cur = String::from(w);
            } else {
                cur = cand;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }

    let mut out = Path2D::default();
    let x_anchor = match align {
        TextAlign::Left => origin.x,
        TextAlign::Center => origin.x + max_width * 0.5,
        TextAlign::Right => origin.x + max_width,
    };
    for (idx, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let pos = Vec2::new(x_anchor, origin.y + (idx as f64) * line_step);
        let p = if let Some(f) = ttf {
            f.layout_text_aligned(line, pos, size, tracking, align)
                .unwrap_or_default()
        } else if outlines {
            text_outlines(line, pos, size, tracking, stroke_weight, align)
        } else {
            text_strokes(line, pos, size, tracking, align)
        };
        out.extend(p);
    }
    out
}
