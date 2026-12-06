//! Color parsing (hex, named CSS, OKLCH), perceptual OKLab & freeform gradients,
//! 16 W3C/PDF/Illustrator compositing blend modes, and WCAG contrast ratio math.

use clipen_geom::Vec2;

/// RGBA color in `[0.0, 1.0]` sRGB space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);

    #[inline]
    pub const fn rgb(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    #[inline]
    pub const fn rgba(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::rgba(
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
            f64::from(a) / 255.0,
        )
    }

    pub fn to_u8(self) -> [u8; 4] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.to_u8();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// Convert sRGB to OKLab `(L, a, b)`.
    pub fn to_oklab(self) -> (f64, f64, f64) {
        let r = srgb_to_linear(self.r);
        let g = srgb_to_linear(self.g);
        let b = srgb_to_linear(self.b);

        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();

        (
            0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
            1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
            0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
        )
    }

    /// Convert OKLab `(L, a, b)` + `alpha` to sRGB.
    pub fn from_oklab(l: f64, a: f64, b: f64, alpha: f64) -> Self {
        let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
        let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
        let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;

        let l3 = l_ * l_ * l_;
        let m3 = m_ * m_ * m_;
        let s3 = s_ * s_ * s_;

        let lr = 4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3;
        let lg = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3;
        let lb = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3;

        Self::rgba(
            linear_to_srgb(lr),
            linear_to_srgb(lg),
            linear_to_srgb(lb),
            alpha.clamp(0.0, 1.0),
        )
    }

    /// Convert perceptual OKLCH (`l` in `0..1`, `c` chroma `0..0.4`, `h_deg` hue degrees) to sRGB.
    pub fn from_oklch(l: f64, c: f64, h_deg: f64, alpha: f64) -> Self {
        let h = h_deg.to_radians();
        Self::from_oklab(l, c * h.cos(), c * h.sin(), alpha)
    }

    /// Parse `#RGB`, `#RRGGBB`, `#RRGGBBAA`, or common CSS color names.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix('#') {
            return match hex.len() {
                3 => {
                    let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                    let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                    let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                    Some(Self::from_u8(r, g, b, 255))
                }
                6 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    Some(Self::from_u8(r, g, b, 255))
                }
                8 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                    Some(Self::from_u8(r, g, b, a))
                }
                _ => None,
            };
        }
        match s.to_ascii_lowercase().as_str() {
            "black" => Some(Self::BLACK),
            "white" => Some(Self::WHITE),
            "none" | "transparent" => Some(Self::TRANSPARENT),
            "red" => Some(Self::from_u8(239, 68, 68, 255)),
            "green" => Some(Self::from_u8(34, 197, 94, 255)),
            "blue" => Some(Self::from_u8(59, 130, 246, 255)),
            "cyan" => Some(Self::from_u8(6, 182, 212, 255)),
            "yellow" => Some(Self::from_u8(234, 179, 8, 255)),
            "orange" => Some(Self::from_u8(249, 115, 22, 255)),
            "purple" => Some(Self::from_u8(168, 85, 247, 255)),
            "gray" | "grey" => Some(Self::from_u8(148, 163, 184, 255)),
            _ => None,
        }
    }

    pub fn lerp(self, rhs: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self::rgba(
            self.r + (rhs.r - self.r) * t,
            self.g + (rhs.g - self.g) * t,
            self.b + (rhs.b - self.b) * t,
            self.a + (rhs.a - self.a) * t,
        )
    }

    /// Perceptual OKLab interpolation (Illustrator 2027 `Method: Perceptual`).
    pub fn lerp_oklab(self, rhs: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let (l0, a0, b0) = self.to_oklab();
        let (l1, a1, b1) = rhs.to_oklab();
        Self::from_oklab(
            l0 + (l1 - l0) * t,
            a0 + (a1 - a0) * t,
            b0 + (b1 - b0) * t,
            self.a + (rhs.a - self.a) * t,
        )
    }

    /// Relative luminance per WCAG 2.1.
    pub fn relative_luminance(self) -> f64 {
        0.2126 * srgb_to_linear(self.r)
            + 0.7152 * srgb_to_linear(self.g)
            + 0.0722 * srgb_to_linear(self.b)
    }

    /// WCAG 2.1 contrast ratio (`1.0..=21.0`).
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

fn srgb_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// All 16 Adobe Illustrator / PDF / W3C compositing blend modes (`TransparencyPanel.eve` + `cBlM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "normal" => Some(Self::Normal),
            "multiply" => Some(Self::Multiply),
            "screen" => Some(Self::Screen),
            "overlay" => Some(Self::Overlay),
            "darken" => Some(Self::Darken),
            "lighten" => Some(Self::Lighten),
            "color_dodge" | "colordodge" => Some(Self::ColorDodge),
            "color_burn" | "colorburn" => Some(Self::ColorBurn),
            "hard_light" | "hardlight" => Some(Self::HardLight),
            "soft_light" | "softlight" => Some(Self::SoftLight),
            "difference" => Some(Self::Difference),
            "exclusion" => Some(Self::Exclusion),
            "hue" => Some(Self::Hue),
            "saturation" => Some(Self::Saturation),
            "color" => Some(Self::Color),
            "luminosity" => Some(Self::Luminosity),
            _ => None,
        }
    }

    pub const fn as_svg(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::ColorDodge => "color-dodge",
            Self::ColorBurn => "color-burn",
            Self::HardLight => "hard-light",
            Self::SoftLight => "soft-light",
            Self::Difference => "difference",
            Self::Exclusion => "exclusion",
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Color => "color",
            Self::Luminosity => "luminosity",
        }
    }

    pub const fn as_pdf(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::ColorDodge => "ColorDodge",
            Self::ColorBurn => "ColorBurn",
            Self::HardLight => "HardLight",
            Self::SoftLight => "SoftLight",
            Self::Difference => "Difference",
            Self::Exclusion => "Exclusion",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Color => "Color",
            Self::Luminosity => "Luminosity",
        }
    }

    /// Blend source `(sr, sg, sb)` over backdrop `(dr, dg, db)` per W3C Compositing Level 1.
    pub fn blend_rgb(self, src: (f64, f64, f64), dst: (f64, f64, f64)) -> (f64, f64, f64) {
        let (sr, sg, sb) = src;
        let (dr, dg, db) = dst;
        match self {
            Self::Normal => src,
            Self::Multiply => (sr * dr, sg * dg, sb * db),
            Self::Screen => (1.0 - (1.0 - sr) * (1.0 - dr), 1.0 - (1.0 - sg) * (1.0 - dg), 1.0 - (1.0 - sb) * (1.0 - db)),
            Self::Darken => (sr.min(dr), sg.min(dg), sb.min(db)),
            Self::Lighten => (sr.max(dr), sg.max(dg), sb.max(db)),
            Self::Difference => ((sr - dr).abs(), (sg - dg).abs(), (sb - db).abs()),
            Self::Exclusion => (sr + dr - 2.0 * sr * dr, sg + dg - 2.0 * sg * dg, sb + db - 2.0 * sb * db),
            Self::Overlay => (hard_light_ch(dr, sr), hard_light_ch(dg, sg), hard_light_ch(db, sb)),
            Self::HardLight => (hard_light_ch(sr, dr), hard_light_ch(sg, dg), hard_light_ch(sb, db)),
            Self::SoftLight => (soft_light_ch(sr, dr), soft_light_ch(sg, dg), soft_light_ch(sb, db)),
            Self::ColorDodge => (dodge_ch(sr, dr), dodge_ch(sg, dg), dodge_ch(sb, db)),
            Self::ColorBurn => (burn_ch(sr, dr), burn_ch(sg, dg), burn_ch(sb, db)),
            Self::Luminosity => set_lum(dst, lum(src)),
            Self::Color => set_lum(src, lum(dst)),
            Self::Saturation => set_lum(set_sat(dst, sat(src)), lum(dst)),
            Self::Hue => set_lum(set_sat(src, sat(dst)), lum(dst)),
        }
    }
}

fn hard_light_ch(s: f64, d: f64) -> f64 {
    if s <= 0.5 {
        (2.0 * s * d).clamp(0.0, 1.0)
    } else {
        (1.0 - 2.0 * (1.0 - s) * (1.0 - d)).clamp(0.0, 1.0)
    }
}

fn soft_light_ch(s: f64, d: f64) -> f64 {
    if s <= 0.5 {
        d - (1.0 - 2.0 * s) * d * (1.0 - d)
    } else {
        let g = if d <= 0.25 {
            ((16.0 * d - 12.0) * d + 4.0) * d
        } else {
            d.sqrt()
        };
        d + (2.0 * s - 1.0) * (g - d)
    }
    .clamp(0.0, 1.0)
}

fn dodge_ch(s: f64, d: f64) -> f64 {
    if d <= 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (d / (1.0 - s)).min(1.0)
    }
}

fn burn_ch(s: f64, d: f64) -> f64 {
    if d >= 1.0 {
        1.0
    } else if s <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - d) / s).min(1.0)
    }
}

fn lum((r, g, b): (f64, f64, f64)) -> f64 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn sat((r, g, b): (f64, f64, f64)) -> f64 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn set_lum((r, g, b): (f64, f64, f64), l: f64) -> (f64, f64, f64) {
    let d = l - lum((r, g, b));
    clip_color((r + d, g + d, b + d))
}

fn clip_color((mut r, mut g, mut b): (f64, f64, f64)) -> (f64, f64, f64) {
    let l = lum((r, g, b));
    let n = r.min(g).min(b);
    let x = r.max(g).max(b);
    if n < 0.0 && (l - n).abs() > 1e-9 {
        let f = l / (l - n);
        r = l + (r - l) * f;
        g = l + (g - l) * f;
        b = l + (b - l) * f;
    }
    if x > 1.0 && (x - l).abs() > 1e-9 {
        let f = (1.0 - l) / (x - l);
        r = l + (r - l) * f;
        g = l + (g - l) * f;
        b = l + (b - l) * f;
    }
    (r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
}

fn set_sat((r, g, b): (f64, f64, f64), s: f64) -> (f64, f64, f64) {
    let mut c = [r, g, b];
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&i, &j| c[i].total_cmp(&c[j]));
    let lo = idx[0];
    let mid = idx[1];
    let hi = idx[2];
    if c[hi] > c[lo] {
        c[mid] = ((c[mid] - c[lo]) * s) / (c[hi] - c[lo]);
        c[hi] = s;
    } else {
        c[mid] = 0.0;
        c[hi] = 0.0;
    }
    c[lo] = 0.0;
    (c[0], c[1], c[2])
}

/// Gradient interpolation space (Illustrator 2027 `GradientPanel`: `Classic` vs `Perceptual`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GradientInterp {
    #[default]
    Classic,
    Perceptual,
}

/// A stop in a linear or radial gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f64,
    pub color: Color,
    /// Midpoint bias in `0.13..=0.87` (default `0.5`, matching Illustrator's diamond midpoint handle).
    pub midpoint: f64,
}

impl GradientStop {
    pub const fn new(offset: f64, color: Color) -> Self {
        Self {
            offset,
            color,
            midpoint: 0.5,
        }
    }
}

/// A 2D color control node inside an Illustrator Freeform Gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreeformPoint {
    pub pos: Vec2,
    pub color: Color,
    pub spread: f64,
}

/// Fill or stroke paint server.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Paint {
    #[default]
    None,
    Solid(Color),
    LinearGradient {
        p0: Vec2,
        p1: Vec2,
        stops: Vec<GradientStop>,
        interp: GradientInterp,
    },
    RadialGradient {
        center: Vec2,
        radius: f64,
        focal: Option<Vec2>,
        stops: Vec<GradientStop>,
        interp: GradientInterp,
    },
    /// Illustrator Freeform Gradient (smooth OKLab Shepard color diffusion from arbitrary 2D nodes).
    FreeformGradient {
        points: Vec<FreeformPoint>,
    },
}

impl Paint {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Evaluate the paint color at a world point `p`.
    pub fn sample_at(&self, p: Vec2) -> Color {
        match self {
            Self::None => Color::TRANSPARENT,
            Self::Solid(c) => *c,
            Self::LinearGradient {
                p0,
                p1,
                stops,
                interp,
            } => {
                let d = *p1 - *p0;
                let len2 = d.length_sq();
                let t = if len2 > 1e-12 {
                    ((p - *p0).dot(d) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                sample_stops(stops, t, *interp)
            }
            Self::RadialGradient {
                center,
                radius,
                focal,
                stops,
                interp,
            } => {
                let origin = focal.unwrap_or(*center);
                let t = (p.dist(origin) / radius.max(1e-9)).clamp(0.0, 1.0);
                sample_stops(stops, t, *interp)
            }
            Self::FreeformGradient { points } => {
                if points.is_empty() {
                    return Color::TRANSPARENT;
                }
                let mut sum_w = 0.0;
                let mut l_acc = 0.0;
                let mut a_acc = 0.0;
                let mut b_acc = 0.0;
                let mut alpha_acc = 0.0;
                for pt in points {
                    let d2 = p.dist_sq(pt.pos);
                    let s2 = (pt.spread.max(1.0)) * (pt.spread.max(1.0));
                    let w = 1.0 / ((d2 + s2) * (d2 + s2));
                    let (l, a, b) = pt.color.to_oklab();
                    l_acc += l * w;
                    a_acc += a * w;
                    b_acc += b * w;
                    alpha_acc += pt.color.a * w;
                    sum_w += w;
                }
                if sum_w > 1e-18 {
                    Color::from_oklab(l_acc / sum_w, a_acc / sum_w, b_acc / sum_w, alpha_acc / sum_w)
                } else {
                    points[0].color
                }
            }
        }
    }
}

fn sample_stops(stops: &[GradientStop], t: f64, interp: GradientInterp) -> Color {
    if stops.is_empty() {
        return Color::TRANSPARENT;
    }
    if t <= stops[0].offset {
        return stops[0].color;
    }
    for w in stops.windows(2) {
        if t <= w[1].offset {
            let span = (w[1].offset - w[0].offset).max(1e-9);
            let raw = ((t - w[0].offset) / span).clamp(0.0, 1.0);
            let mid = w[0].midpoint.clamp(0.13, 0.87);
            let frac = if (mid - 0.5).abs() < 1e-4 {
                raw
            } else {
                raw.powf(0.5_f64.ln() / mid.ln())
            };
            return match interp {
                GradientInterp::Classic => w[0].color.lerp(w[1].color, frac),
                GradientInterp::Perceptual => w[0].color.lerp_oklab(w[1].color, frac),
            };
        }
    }
    stops[stops.len() - 1].color
}
