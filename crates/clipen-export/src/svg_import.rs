//! Pure-Rust SVG 1.1 importer (`<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`,
//! `<polyline>`, `<polygon>`, `<g transform="...">`, `<style>` classes, `viewBox`).
//! Zero external dependencies — enables `load("logo.svg")` and `clipen import icon.svg`.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt;

use clipen_geom::{
    circle, ellipse, line, polyline, rect, Affine2, CubicBez, LineSeg, Path2D, QuadBez, Segment,
    Subpath, Vec2,
};
use clipen_scene::{Artboard, BlendMode, Color, Document, FillRule, Paint, Shape, StrokeStyle, Units};
use clipen_topo::{CapStyle, JoinStyle};

/// Errors returned while importing an SVG string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgImportError {
    NotSvg,
    Empty,
}

impl fmt::Display for SvgImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSvg => f.write_str("input does not contain an <svg> root element"),
            Self::Empty => f.write_str("empty SVG input"),
        }
    }
}

impl std::error::Error for SvgImportError {}

#[derive(Debug, Clone)]
struct StyleState {
    fill: Paint,
    stroke: Option<Color>,
    stroke_width: f64,
    cap: CapStyle,
    join: JoinStyle,
    dash: Vec<f64>,
    opacity: f64,
    fill_rule: FillRule,
    blend_mode: BlendMode,
}

impl Default for StyleState {
    fn default() -> Self {
        Self {
            fill: Paint::Solid(Color::BLACK),
            stroke: None,
            stroke_width: 1.0,
            cap: CapStyle::Butt,
            join: JoinStyle::Sharp,
            dash: Vec::new(),
            opacity: 1.0,
            fill_rule: FillRule::NonZero,
            blend_mode: BlendMode::Normal,
        }
    }
}

/// Import an SVG 1.1 document string into a Clipen [`Document`].
pub fn import_svg(src: &str) -> Result<Document, SvgImportError> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return Err(SvgImportError::Empty);
    }
    if !trimmed.contains("<svg") {
        return Err(SvgImportError::NotSvg);
    }

    let css_classes = extract_css_classes(trimmed);

    let mut doc = Document {
        artboard: Artboard {
            width: 800.0,
            height: 600.0,
            units: Units::Px,
            bleed: 0.0,
            background: None,
            ..Artboard::default()
        },
        ..Document::default()
    };

    let mut xf_stack: Vec<Affine2> = vec![Affine2::IDENTITY];
    let mut style_stack: Vec<StyleState> = vec![StyleState::default()];
    let mut skip_defs_depth = 0usize;
    let mut shape_idx = 0usize;
    let mut vb_offset = Vec2::ZERO;

    let tokens = tokenize_xml_tags(trimmed);
    for tok in tokens {
        let tag = tok.trim();
        if tag.is_empty() || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(closing) = tag.strip_prefix('/') {
            let name = closing.split_whitespace().next().unwrap_or("");
            match name {
                "defs" | "clipPath" | "mask" | "linearGradient" | "radialGradient" | "marker"
                | "pattern" | "symbol" | "filter" | "style" => {
                    skip_defs_depth = skip_defs_depth.saturating_sub(1);
                }
                "g" | "svg" => {
                    if xf_stack.len() > 1 {
                        xf_stack.pop();
                    }
                    if style_stack.len() > 1 {
                        style_stack.pop();
                    }
                }
                _ => {}
            }
            continue;
        }

        let self_closing = tag.ends_with('/');
        let body = if self_closing {
            &tag[..tag.len() - 1]
        } else {
            tag
        };
        let (elem_name, attrs) = parse_tag_name_and_attrs(body);

        if matches!(
            elem_name,
            "defs"
                | "clipPath"
                | "mask"
                | "linearGradient"
                | "radialGradient"
                | "marker"
                | "pattern"
                | "symbol"
                | "filter"
                | "style"
        ) {
            if !self_closing {
                skip_defs_depth += 1;
            }
            continue;
        }
        if skip_defs_depth > 0 {
            continue;
        }

        let parent_xf = *xf_stack.last().unwrap_or(&Affine2::IDENTITY);
        let local_xf = attrs
            .get("transform")
            .map_or(Affine2::IDENTITY, |t| parse_svg_transform(t));
        let cur_xf = parent_xf.then(local_xf);

        let mut cur_style = style_stack.last().cloned().unwrap_or_default();
        apply_attrs_to_style(&mut cur_style, &attrs, &css_classes);

        match elem_name {
            "svg" => {
                if let Some(vb) = attrs.get("viewBox") {
                    let nums = parse_number_list(vb);
                    if nums.len() >= 4 {
                        vb_offset = Vec2::new(-nums[0], -nums[1]);
                        doc.artboard.width = nums[2].max(1.0);
                        doc.artboard.height = nums[3].max(1.0);
                    }
                } else {
                    if let Some(w) = attrs.get("width").and_then(|s| parse_svg_len(s)) {
                        doc.artboard.width = w.max(1.0);
                    }
                    if let Some(h) = attrs.get("height").and_then(|s| parse_svg_len(s)) {
                        doc.artboard.height = h.max(1.0);
                    }
                }
                if !self_closing {
                    let root_xf = Affine2::translate(vb_offset.x, vb_offset.y).then(cur_xf);
                    xf_stack.push(root_xf);
                    style_stack.push(cur_style);
                }
            }
            "g" => {
                if !self_closing {
                    xf_stack.push(cur_xf);
                    style_stack.push(cur_style);
                }
            }
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
                let raw_path = match elem_name {
                    "path" => attrs
                        .get("d")
                        .map(|d| parse_svg_path_d(d))
                        .unwrap_or_default(),
                    "rect" => {
                        let x = get_f64(&attrs, "x", 0.0);
                        let y = get_f64(&attrs, "y", 0.0);
                        let w = get_f64(&attrs, "width", 0.0);
                        let h = get_f64(&attrs, "height", 0.0);
                        let rx = get_f64(&attrs, "rx", 0.0);
                        let ry = get_f64(&attrs, "ry", rx);
                        let r = rx.max(ry);
                        if w > 0.0 && h > 0.0 {
                            rect(Vec2::new(x, y), w, h, r)
                        } else {
                            Path2D::default()
                        }
                    }
                    "circle" => {
                        let cx = get_f64(&attrs, "cx", 0.0);
                        let cy = get_f64(&attrs, "cy", 0.0);
                        let r = get_f64(&attrs, "r", 0.0);
                        if r > 0.0 {
                            circle(Vec2::new(cx, cy), r)
                        } else {
                            Path2D::default()
                        }
                    }
                    "ellipse" => {
                        let cx = get_f64(&attrs, "cx", 0.0);
                        let cy = get_f64(&attrs, "cy", 0.0);
                        let rx = get_f64(&attrs, "rx", 0.0);
                        let ry = get_f64(&attrs, "ry", 0.0);
                        if rx > 0.0 && ry > 0.0 {
                            ellipse(Vec2::new(cx, cy), rx, ry, 0.0)
                        } else {
                            Path2D::default()
                        }
                    }
                    "line" => {
                        let x1 = get_f64(&attrs, "x1", 0.0);
                        let y1 = get_f64(&attrs, "y1", 0.0);
                        let x2 = get_f64(&attrs, "x2", 0.0);
                        let y2 = get_f64(&attrs, "y2", 0.0);
                        line(Vec2::new(x1, y1), Vec2::new(x2, y2))
                    }
                    "polyline" | "polygon" => {
                        let nums = attrs
                            .get("points")
                            .map(|s| parse_number_list(s))
                            .unwrap_or_default();
                        let pts: Vec<Vec2> = nums
                            .chunks_exact(2)
                            .map(|c| Vec2::new(c[0], c[1]))
                            .collect();
                        if pts.len() >= 2 {
                            polyline(&pts, elem_name == "polygon")
                        } else {
                            Path2D::default()
                        }
                    }
                    _ => Path2D::default(),
                };
                if !raw_path.is_empty() {
                    shape_idx += 1;
                    let name = attrs
                        .get("id")
                        .cloned()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("svg_{shape_idx}"));
                    let mut shape = Shape::new(name, raw_path.transform(cur_xf));
                    shape.fill = if elem_name == "line" || elem_name == "polyline" {
                        if attrs.contains_key("fill") {
                            cur_style.fill.clone()
                        } else {
                            Paint::None
                        }
                    } else {
                        cur_style.fill.clone()
                    };
                    shape.fill_rule = cur_style.fill_rule;
                    shape.opacity = cur_style.opacity;
                    shape.blend_mode = cur_style.blend_mode;
                    shape.stroke = cur_style.stroke.map(|c| StrokeStyle {
                        paint: Paint::Solid(c),
                        width: cur_style.stroke_width,
                        cap: cur_style.cap,
                        join: cur_style.join,
                        dash: cur_style.dash.clone(),
                        ..StrokeStyle::default()
                    });
                    doc.shapes.push(shape);
                }
            }
            _ => {}
        }
    }

    Ok(doc)
}

fn tokenize_xml_tags(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Skip XML comments <!-- ... -->
            if src[i..].starts_with("<!--") {
                if let Some(end) = src[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                break;
            }
            let start = i + 1;
            let mut j = start;
            let mut quote: Option<u8> = None;
            while j < bytes.len() {
                let b = bytes[j];
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }
            if j < bytes.len() {
                out.push(&src[start..j]);
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn parse_tag_name_and_attrs(body: &str) -> (&str, BTreeMap<String, String>) {
    let body = body.trim();
    let name_end = body
        .find(|c: char| c.is_whitespace())
        .unwrap_or(body.len());
    let name = &body[..name_end];
    let mut attrs = BTreeMap::new();
    let mut rest = body[name_end..].trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else {
            break;
        };
        let key = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let (val, next_rest) = if let Some(stripped) = after.strip_prefix('"') {
            if let Some(end_q) = stripped.find('"') {
                (&stripped[..end_q], &stripped[end_q + 1..])
            } else {
                break;
            }
        } else if let Some(stripped) = after.strip_prefix('\'') {
            if let Some(end_q) = stripped.find('\'') {
                (&stripped[..end_q], &stripped[end_q + 1..])
            } else {
                break;
            }
        } else {
            let sp = after
                .find(|c: char| c.is_whitespace())
                .unwrap_or(after.len());
            (&after[..sp], &after[sp..])
        };
        if !key.is_empty() {
            attrs.insert(key.to_owned(), val.to_owned());
        }
        rest = next_rest.trim_start();
    }
    (name, attrs)
}

fn extract_css_classes(src: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    let mut cursor = 0usize;
    while let Some(s) = src[cursor..].find("<style") {
        let start = cursor + s;
        let Some(gt) = src[start..].find('>') else {
            break;
        };
        let content_start = start + gt + 1;
        let Some(end) = src[content_start..].find("</style>") else {
            break;
        };
        let css = &src[content_start..content_start + end];
        cursor = content_start + end + 8;

        for rule in css.split('}') {
            let Some((sel, decls)) = rule.split_once('{') else {
                continue;
            };
            let props = parse_css_declarations(decls);
            for part in sel.split(',') {
                let p = part.trim();
                if let Some(cls) = p.strip_prefix('.') {
                    map.insert(cls.trim().to_owned(), props.clone());
                }
            }
        }
    }
    map
}

fn parse_css_declarations(decls: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for item in decls.split(';') {
        if let Some((k, v)) = item.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    out
}

fn apply_attrs_to_style(
    st: &mut StyleState,
    attrs: &BTreeMap<String, String>,
    classes: &BTreeMap<String, BTreeMap<String, String>>,
) {
    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    if let Some(cls_attr) = attrs.get("class") {
        for cls in cls_attr.split_whitespace() {
            if let Some(props) = classes.get(cls) {
                for (k, v) in props {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
    }
    for key in [
        "fill",
        "stroke",
        "stroke-width",
        "stroke-linecap",
        "stroke-linejoin",
        "stroke-dasharray",
        "opacity",
        "fill-rule",
        "mix-blend-mode",
    ] {
        if let Some(v) = attrs.get(key) {
            merged.insert(key.to_owned(), v.clone());
        }
    }
    if let Some(style_attr) = attrs.get("style") {
        for (k, v) in parse_css_declarations(style_attr) {
            merged.insert(k, v);
        }
    }

    if let Some(v) = merged.get("fill") {
        if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
            st.fill = Paint::None;
        } else if let Some(c) = parse_svg_color(v) {
            st.fill = Paint::Solid(c);
        }
    }
    if let Some(v) = merged.get("stroke") {
        if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
            st.stroke = None;
        } else if let Some(c) = parse_svg_color(v) {
            st.stroke = Some(c);
        }
    }
    if let Some(v) = merged.get("stroke-width").and_then(|s| parse_svg_len(s)) {
        st.stroke_width = v.max(0.0);
    }
    if let Some(v) = merged.get("stroke-linecap") {
        st.cap = match v.as_str() {
            "round" => CapStyle::Round,
            "square" => CapStyle::Square,
            _ => CapStyle::Butt,
        };
    }
    if let Some(v) = merged.get("stroke-linejoin") {
        st.join = match v.as_str() {
            "round" => JoinStyle::Round,
            "bevel" => JoinStyle::Bevel,
            _ => JoinStyle::Sharp,
        };
    }
    if let Some(v) = merged.get("stroke-dasharray") {
        if v.eq_ignore_ascii_case("none") {
            st.dash.clear();
        } else {
            st.dash = parse_number_list(v);
        }
    }
    if let Some(v) = merged.get("opacity").and_then(|s| s.parse::<f64>().ok()) {
        st.opacity = (st.opacity * v).clamp(0.0, 1.0);
    }
    if let Some(v) = merged.get("fill-rule") {
        st.fill_rule = if v.eq_ignore_ascii_case("evenodd") {
            FillRule::EvenOdd
        } else {
            FillRule::NonZero
        };
    }
    if let Some(v) = merged.get("mix-blend-mode").and_then(|s| BlendMode::parse(s)) {
        st.blend_mode = v;
    }
}

fn parse_svg_color(s: &str) -> Option<Color> {
    let t = s.trim();
    if let Some(c) = Color::parse(t) {
        return Some(c);
    }
    if let Some(inner) = t
        .strip_prefix("rgb(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let nums = parse_number_list(inner);
        if nums.len() >= 3 {
            return Some(Color::rgb(
                (nums[0] / 255.0).clamp(0.0, 1.0),
                (nums[1] / 255.0).clamp(0.0, 1.0),
                (nums[2] / 255.0).clamp(0.0, 1.0),
            ));
        }
    }
    match t.to_ascii_lowercase().as_str() {
        "black" => Some(Color::BLACK),
        "white" => Some(Color::WHITE),
        "red" => Some(Color::rgb(1.0, 0.0, 0.0)),
        "green" => Some(Color::rgb(0.0, 0.502, 0.0)),
        "blue" => Some(Color::rgb(0.0, 0.0, 1.0)),
        "yellow" => Some(Color::rgb(1.0, 1.0, 0.0)),
        "cyan" | "aqua" => Some(Color::rgb(0.0, 1.0, 1.0)),
        "magenta" | "fuchsia" => Some(Color::rgb(1.0, 0.0, 1.0)),
        "gray" | "grey" => Some(Color::rgb(0.5, 0.5, 0.5)),
        "orange" => Some(Color::rgb(1.0, 0.647, 0.0)),
        _ => None,
    }
}

fn parse_svg_len(s: &str) -> Option<f64> {
    let t = s.trim();
    let num_end = t
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E'))
        .unwrap_or(t.len());
    let val = t[..num_end].parse::<f64>().ok()?;
    let unit = t[num_end..].trim();
    let mult = match unit {
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        "pt" => 96.0 / 72.0,
        _ => 1.0,
    };
    Some(val * mult)
}

fn get_f64(attrs: &BTreeMap<String, String>, key: &str, default: f64) -> f64 {
    attrs
        .get(key)
        .and_then(|s| parse_svg_len(s))
        .unwrap_or(default)
}

fn parse_svg_transform(src: &str) -> Affine2 {
    let mut xf = Affine2::IDENTITY;
    let mut rest = src.trim();
    while !rest.is_empty() {
        let Some(lp) = rest.find('(') else {
            break;
        };
        let Some(rp) = rest[lp..].find(')') else {
            break;
        };
        let op = rest[..lp].trim();
        let nums = parse_number_list(&rest[lp + 1..lp + rp]);
        let step = match op {
            "translate" => {
                let tx = nums.first().copied().unwrap_or(0.0);
                let ty = nums.get(1).copied().unwrap_or(0.0);
                Affine2::translate(tx, ty)
            }
            "scale" => {
                let sx = nums.first().copied().unwrap_or(1.0);
                let sy = nums.get(1).copied().unwrap_or(sx);
                Affine2::scale(sx, sy)
            }
            "rotate" => {
                let deg = nums.first().copied().unwrap_or(0.0);
                let rad = deg.to_radians();
                if nums.len() >= 3 {
                    let cx = nums[1];
                    let cy = nums[2];
                    Affine2::translate(cx, cy)
                        .then(Affine2::rotate(rad))
                        .then(Affine2::translate(-cx, -cy))
                } else {
                    Affine2::rotate(rad)
                }
            }
            "matrix" if nums.len() >= 6 => {
                Affine2::new(nums[0], nums[1], nums[2], nums[3], nums[4], nums[5])
            }
            "skewX" => {
                let t = nums.first().copied().unwrap_or(0.0).to_radians().tan();
                Affine2::new(1.0, 0.0, t, 1.0, 0.0, 0.0)
            }
            "skewY" => {
                let t = nums.first().copied().unwrap_or(0.0).to_radians().tan();
                Affine2::new(1.0, t, 0.0, 1.0, 0.0, 0.0)
            }
            _ => Affine2::IDENTITY,
        };
        xf = xf.then(step);
        rest = rest[lp + rp + 1..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    xf
}

fn parse_number_list(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if let Some((v, next_i)) = scan_svg_number(s, i) {
            out.push(v);
            i = next_i;
        } else {
            i += 1;
        }
    }
    out
}

fn scan_svg_number(s: &str, start: usize) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let mut i = start;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut has_digit = false;
    while i < b.len() && b[i].is_ascii_digit() {
        has_digit = true;
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            has_digit = true;
            i += 1;
        }
    }
    if !has_digit {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    s[start..i].parse::<f64>().ok().map(|v| (v, i))
}

/// Parse an SVG `d="..."` path string into an exact [`Path2D`].
pub fn parse_svg_path_d(d: &str) -> Path2D {
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = b'\0';
    let mut cur = Vec2::ZERO;
    let mut start = Vec2::ZERO;
    let mut last_cubic_ctrl: Option<Vec2> = None;
    let mut last_quad_ctrl: Option<Vec2> = None;
    let mut subpaths: Vec<Subpath> = Vec::new();
    let mut segs: Vec<Segment> = Vec::new();

    let skip_ws = |idx: &mut usize| {
        while *idx < bytes.len() && (bytes[*idx].is_ascii_whitespace() || bytes[*idx] == b',') {
            *idx += 1;
        }
    };
    let next_num = |idx: &mut usize| -> Option<f64> {
        skip_ws(idx);
        let (v, ni) = scan_svg_number(d, *idx)?;
        *idx = ni;
        Some(v)
    };
    let next_flag = |idx: &mut usize| -> Option<bool> {
        skip_ws(idx);
        if *idx < bytes.len() && (bytes[*idx] == b'0' || bytes[*idx] == b'1') {
            let f = bytes[*idx] == b'1';
            *idx += 1;
            Some(f)
        } else {
            None
        }
    };

    while i < bytes.len() {
        skip_ws(&mut i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i];
            i += 1;
        } else if cmd == b'\0' {
            i += 1;
            continue;
        }

        match cmd {
            b'M' | b'm' => {
                if !segs.is_empty() {
                    subpaths.push(Subpath::new(std::mem::take(&mut segs), false));
                }
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let p = if cmd == b'm' {
                    cur + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                cur = p;
                start = p;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                // Subsequent coordinate pairs after M/m are implicit L/l
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let p = if cmd == b'l' {
                    cur + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                if p.dist(cur) > 1e-9 {
                    segs.push(Segment::Line(LineSeg::new(cur, p)));
                }
                cur = p;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                let nx = if cmd == b'h' { cur.x + x } else { x };
                let p = Vec2::new(nx, cur.y);
                if p.dist(cur) > 1e-9 {
                    segs.push(Segment::Line(LineSeg::new(cur, p)));
                }
                cur = p;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                let ny = if cmd == b'v' { cur.y + y } else { y };
                let p = Vec2::new(cur.x, ny);
                if p.dist(cur) > 1e-9 {
                    segs.push(Segment::Line(LineSeg::new(cur, p)));
                }
                cur = p;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let base = if cmd == b'c' { cur } else { Vec2::ZERO };
                let p1 = base + Vec2::new(x1, y1);
                let p2 = base + Vec2::new(x2, y2);
                let p3 = base + Vec2::new(x3, y3);
                segs.push(Segment::Cubic(CubicBez::new(cur, p1, p2, p3)));
                cur = p3;
                last_cubic_ctrl = Some(p2);
                last_quad_ctrl = None;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let p1 = last_cubic_ctrl.map_or(cur, |c| cur * 2.0 - c);
                let base = if cmd == b's' { cur } else { Vec2::ZERO };
                let p2 = base + Vec2::new(x2, y2);
                let p3 = base + Vec2::new(x3, y3);
                segs.push(Segment::Cubic(CubicBez::new(cur, p1, p2, p3)));
                cur = p3;
                last_cubic_ctrl = Some(p2);
                last_quad_ctrl = None;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let base = if cmd == b'q' { cur } else { Vec2::ZERO };
                let p1 = base + Vec2::new(x1, y1);
                let p2 = base + Vec2::new(x2, y2);
                segs.push(Segment::Quad(QuadBez::new(cur, p1, p2)));
                cur = p2;
                last_quad_ctrl = Some(p1);
                last_cubic_ctrl = None;
            }
            b'T' | b't' => {
                let (Some(x2), Some(y2)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let p1 = last_quad_ctrl.map_or(cur, |c| cur * 2.0 - c);
                let base = if cmd == b't' { cur } else { Vec2::ZERO };
                let p2 = base + Vec2::new(x2, y2);
                segs.push(Segment::Quad(QuadBez::new(cur, p1, p2)));
                cur = p2;
                last_quad_ctrl = Some(p1);
                last_cubic_ctrl = None;
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(x_rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_flag(&mut i),
                    next_flag(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let end = if cmd == b'a' {
                    cur + Vec2::new(x, y)
                } else {
                    Vec2::new(x, y)
                };
                svg_arc_to_cubics(cur, end, rx, ry, x_rot, large, sweep, &mut segs);
                cur = end;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'Z' | b'z' => {
                if cur.dist(start) > 1e-6 {
                    segs.push(Segment::Line(LineSeg::new(cur, start)));
                }
                if !segs.is_empty() {
                    subpaths.push(Subpath::new(std::mem::take(&mut segs), true));
                }
                cur = start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cmd = b'\0';
            }
            _ => {
                cmd = b'\0';
            }
        }
    }
    if !segs.is_empty() {
        subpaths.push(Subpath::new(segs, false));
    }
    Path2D::new(subpaths)
}

/// Exact W3C SVG F.6.5 endpoint-to-center elliptical arc conversion into cubic Beziers.
#[allow(clippy::too_many_arguments)]
fn svg_arc_to_cubics(
    p0: Vec2,
    p1: Vec2,
    rx_in: f64,
    ry_in: f64,
    x_rot_deg: f64,
    large_arc: bool,
    sweep: bool,
    out: &mut Vec<Segment>,
) {
    if p0.dist(p1) < 1e-9 {
        return;
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx < 1e-9 || ry < 1e-9 {
        out.push(Segment::Line(LineSeg::new(p0, p1)));
        return;
    }
    let phi = x_rot_deg.to_radians();
    let (sin_p, cos_p) = phi.sin_cos();

    let dx2 = (p0.x - p1.x) * 0.5;
    let dy2 = (p0.y - p1.y) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-18);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);

    let cx = cos_p * cxp - sin_p * cyp + (p0.x + p1.x) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (p0.y + p1.y) * 0.5;

    let vec_angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-18);
        let a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 { -a } else { a }
    };

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let n_segs = ((dtheta.abs() / (PI * 0.5)).ceil() as usize).max(1);
    let delta = dtheta / (n_segs as f64);
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    let eval_pt = |a: f64| -> Vec2 {
        let (sa, ca) = a.sin_cos();
        Vec2::new(
            cx + cos_p * rx * ca - sin_p * ry * sa,
            cy + sin_p * rx * ca + cos_p * ry * sa,
        )
    };
    let eval_tan = |a: f64| -> Vec2 {
        let (sa, ca) = a.sin_cos();
        Vec2::new(
            -cos_p * rx * sa - sin_p * ry * ca,
            -sin_p * rx * sa + cos_p * ry * ca,
        )
    };

    for k in 0..n_segs {
        let a0 = theta1 + delta * (k as f64);
        let a1 = a0 + delta;
        let q0 = if k == 0 { p0 } else { eval_pt(a0) };
        let q3 = if k + 1 == n_segs { p1 } else { eval_pt(a1) };
        let q1 = q0 + eval_tan(a0) * alpha;
        let q2 = q3 - eval_tan(a1) * alpha;
        out.push(Segment::Cubic(CubicBez::new(q0, q1, q2, q3)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_import_round_trip_primitives_paths_and_transforms() {
        let svg = r##"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">
  <style>.brand{fill:#38bdf8;stroke:#ffffff;stroke-width:2;}</style>
  <g transform="translate(10, 5)">
    <rect id="card" x="0" y="0" width="80" height="40" rx="6" class="brand"/>
    <circle id="dot" cx="120" cy="25" r="15" fill="#f43f5e"/>
    <path id="arch" d="M 10 80 A 20 20 0 0 1 50 80 Z" fill="#76e891"/>
  </g>
</svg>"##;
        let doc = import_svg(svg).expect("svg import");
        assert!((doc.artboard.width - 200.0).abs() < 1e-6);
        assert_eq!(doc.shapes.len(), 3);
        assert_eq!(doc.shapes[0].name, "card");
        assert_eq!(doc.shapes[1].name, "dot");
        assert_eq!(doc.shapes[2].name, "arch");
        assert!(doc.shapes[2].path.area().abs() > 500.0);
    }
}
