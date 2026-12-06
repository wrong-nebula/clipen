//! Document, Artboard (Illustrator Y-down default + optional CAD Y-up), Shape, and Lint diff.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use clipen_geom::{Affine2, BBox, LineSeg, Path2D, Segment};
use clipen_topo::{audit_path, ArrowStyle, CapStyle, JoinStyle};

use crate::color::{BlendMode, Color, Paint};

/// Document physical or screen units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Units {
    #[default]
    Px,
    Mm,
    Pt,
    In,
}

impl Units {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Mm => "mm",
            Self::Pt => "pt",
            Self::In => "in",
        }
    }

    /// Conversion factor from these units to PDF points (`1 pt = 1/72 in`).
    pub const fn to_pt(self) -> f64 {
        match self {
            Self::Px => 0.75,
            Self::Mm => 72.0 / 25.4,
            Self::Pt => 1.0,
            Self::In => 72.0,
        }
    }
}

/// Vertical axis orientation (`Illustrator` = Y-down default; `Cad` = Y-up MoI3D/Forma).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoordSystem {
    #[default]
    Illustrator,
    Cad,
}

/// Artboard coordinate origin placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OriginMode {
    #[default]
    TopLeft,
    Center,
}

/// Artboard canvas specification.
#[derive(Debug, Clone, PartialEq)]
pub struct Artboard {
    pub name: String,
    pub offset: clipen_geom::Vec2,
    pub width: f64,
    pub height: f64,
    pub units: Units,
    pub bleed: f64,
    pub coords: CoordSystem,
    pub origin: OriginMode,
    pub background: Option<Color>,
}

impl Default for Artboard {
    fn default() -> Self {
        Self {
            name: "Artboard 1".to_owned(),
            offset: clipen_geom::Vec2::ZERO,
            width: 800.0,
            height: 600.0,
            units: Units::Px,
            bleed: 0.0,
            coords: CoordSystem::Illustrator,
            origin: OriginMode::TopLeft,
            background: Some(Color::WHITE),
        }
    }
}

impl Artboard {
    /// Bounds in document coordinates (including bleed).
    pub fn bounds_with_bleed(&self) -> BBox {
        let b = self.bleed;
        let off = self.offset;
        match self.origin {
            OriginMode::TopLeft => BBox::new(
                clipen_geom::Vec2::new(off.x - b, off.y - b),
                clipen_geom::Vec2::new(off.x + self.width + b, off.y + self.height + b),
            ),
            OriginMode::Center => BBox::new(
                clipen_geom::Vec2::new(off.x - self.width * 0.5 - b, off.y - self.height * 0.5 - b),
                clipen_geom::Vec2::new(off.x + self.width * 0.5 + b, off.y + self.height * 0.5 + b),
            ),
        }
    }

    /// Affine transform converting document coordinates into canonical SVG viewport coordinates
    /// (`[0..width, 0..height]`, Y-down).
    pub fn to_svg_transform(&self) -> Affine2 {
        let shift = Affine2::translate(-self.offset.x, -self.offset.y);
        let base = match (self.coords, self.origin) {
            (CoordSystem::Illustrator, OriginMode::TopLeft) => Affine2::IDENTITY,
            (CoordSystem::Illustrator, OriginMode::Center) => {
                Affine2::translate(self.width * 0.5, self.height * 0.5)
            }
            (CoordSystem::Cad, OriginMode::TopLeft) => {
                Affine2::translate(0.0, self.height).then(Affine2::scale(1.0, -1.0))
            }
            (CoordSystem::Cad, OriginMode::Center) => {
                Affine2::translate(self.width * 0.5, self.height * 0.5)
                    .then(Affine2::scale(1.0, -1.0))
            }
        };
        base.then(shift)
    }
}

/// SVG / Illustrator fill winding rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

/// Illustrator stroke alignment relative to path contour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrokeAlign {
    #[default]
    Center,
    Inside,
    Outside,
}

/// Complete vector stroke specification (supports Illustrator arrowheads & dash alignment).
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    pub paint: Paint,
    pub width: f64,
    pub cap: CapStyle,
    pub join: JoinStyle,
    pub miter_limit: f64,
    pub dash: Vec<f64>,
    pub align: StrokeAlign,
    pub arrow_start: ArrowStyle,
    pub arrow_end: ArrowStyle,
    pub arrow_scale: f64,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            paint: Paint::Solid(Color::BLACK),
            width: 1.0,
            cap: CapStyle::Round,
            join: JoinStyle::Round,
            miter_limit: 4.0,
            dash: Vec::new(),
            align: StrokeAlign::Center,
            arrow_start: ArrowStyle::None,
            arrow_end: ArrowStyle::None,
            arrow_scale: 1.0,
        }
    }
}

/// A named vector shape on a layer inside a [`Document`] with Illustrator Appearance Stack support.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub name: String,
    pub layer: String,
    pub path: Path2D,
    pub fill: Paint,
    pub extra_fills: Vec<Paint>,
    pub fill_rule: FillRule,
    pub stroke: Option<StrokeStyle>,
    pub extra_strokes: Vec<StrokeStyle>,
    pub opacity: f64,
    pub blend_mode: BlendMode,
    pub clip_path: Option<Path2D>,
    /// Optional Illustrator Opacity Mask `(mask_path, invert)`.
    pub opacity_mask: Option<(Path2D, bool)>,
    pub visible: bool,
}

impl Shape {
    pub fn new(name: impl Into<String>, path: Path2D) -> Self {
        Self {
            name: name.into(),
            layer: "default".to_owned(),
            path,
            fill: Paint::None,
            extra_fills: Vec::new(),
            fill_rule: FillRule::NonZero,
            stroke: Some(StrokeStyle::default()),
            extra_strokes: Vec::new(),
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clip_path: None,
            opacity_mask: None,
            visible: true,
        }
    }

    pub fn all_fills(&self) -> impl Iterator<Item = &Paint> {
        std::iter::once(&self.fill)
            .chain(self.extra_fills.iter())
            .filter(|p| !p.is_none())
    }

    pub fn all_strokes(&self) -> impl Iterator<Item = &StrokeStyle> {
        self.stroke
            .iter()
            .chain(self.extra_strokes.iter())
            .filter(|s| !s.paint.is_none() && s.width > 0.0)
    }
}

/// Summary of automatic geometric repairs applied by [`Document::repair`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairReport {
    pub collapsed_segments: usize,
    pub closed_open_fills: usize,
    pub cleared_line_fills: usize,
    pub dropped_slivers: usize,
    pub shapes_touched: usize,
}

impl RepairReport {
    pub fn total_fixes(&self) -> usize {
        self.collapsed_segments
            + self.closed_open_fills
            + self.cleared_line_fills
            + self.dropped_slivers
    }

    pub fn format_summary(&self) -> String {
        format!(
            "REPAIR shapes={} fixes={} (closed_open_fills={} cleared_line_fills={} dropped_slivers={} collapsed_segs={})",
            self.shapes_touched,
            self.total_fixes(),
            self.closed_open_fills,
            self.cleared_line_fills,
            self.dropped_slivers,
            self.collapsed_segments
        )
    }
}

/// Aggregated deterministic lint report for a [`Document`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LintSummary {
    pub self_intersections: usize,
    pub open_fills: usize,
    pub slivers: usize,
    pub out_of_bounds: usize,
    pub warnings: Vec<String>,
}

impl LintSummary {
    pub fn is_clean(&self) -> bool {
        self.self_intersections == 0 && self.open_fills == 0 && self.slivers == 0
    }
}

/// Complete Clipen 2D vector document (supports single or multi-artboard layouts).
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub artboard: Artboard,
    pub extra_artboards: Vec<Artboard>,
    pub seed: u64,
    pub active_layer: String,
    pub swatches: BTreeMap<String, Color>,
    pub shapes: Vec<Shape>,
    pub query_outputs: Vec<String>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            artboard: Artboard::default(),
            extra_artboards: Vec::new(),
            seed: 42,
            active_layer: "default".to_owned(),
            swatches: BTreeMap::new(),
            shapes: Vec::new(),
            query_outputs: Vec::new(),
        }
    }
}

impl Document {
    /// All artboards in document order (primary artboard followed by any extra artboards).
    pub fn all_artboards(&self) -> Vec<&Artboard> {
        std::iter::once(&self.artboard)
            .chain(self.extra_artboards.iter())
            .collect()
    }

    /// Build a view of this document focused on the `idx`-th artboard.
    pub fn for_artboard(&self, idx: usize) -> Option<Self> {
        let ab = self.all_artboards().get(idx).copied()?.clone();
        let mut clone = self.clone();
        clone.artboard = ab;
        clone.extra_artboards.clear();
        Some(clone)
    }
    pub fn upsert_shape(&mut self, shape: Shape) {
        if let Some(existing) = self.shapes.iter_mut().find(|s| s.name == shape.name) {
            *existing = shape;
        } else {
            self.shapes.push(shape);
        }
    }

    pub fn find_shape(&self, name: &str) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.name == name)
    }

    /// Deterministically heal common geometric & topological defects:
    /// - drops zero-length degenerate segments (`len < 1e-6`),
    /// - drops zero-area micro-sliver closed loops (`area < 1e-4`),
    /// - closes open multi-segment filled contours (or strips invalid fill on single open lines).
    pub fn repair(&mut self) -> RepairReport {
        let mut rep = RepairReport::default();
        for shape in &mut self.shapes {
            if !shape.visible {
                continue;
            }
            let mut touched = false;
            let has_fill = !shape.fill.is_none();
            let mut kept_subpaths = Vec::with_capacity(shape.path.subpaths.len());

            for mut sp in std::mem::take(&mut shape.path.subpaths) {
                let before_segs = sp.segments.len();
                sp.segments.retain(|seg| seg.length() > 1e-6);
                let removed = before_segs.saturating_sub(sp.segments.len());
                if removed > 0 {
                    rep.collapsed_segments += removed;
                    touched = true;
                }
                if sp.segments.is_empty() {
                    continue;
                }
                if sp.closed {
                    let area = sp.signed_area().abs();
                    let perim = sp.length();
                    if area < 1e-4 && perim > 1e-3 {
                        rep.dropped_slivers += 1;
                        touched = true;
                        continue;
                    }
                } else if has_fill {
                    let is_polygon_like = sp.segments.len() >= 2
                        || !matches!(sp.segments.first(), Some(Segment::Line(_)));
                    if is_polygon_like {
                        if let (Some(p0), Some(p1)) = (sp.start(), sp.end()) {
                            if (p1 - p0).length() > 1e-6 {
                                sp.segments.push(Segment::Line(LineSeg::new(p1, p0)));
                            }
                            sp.closed = true;
                            rep.closed_open_fills += 1;
                            touched = true;
                        }
                    } else {
                        shape.fill = Paint::None;
                        rep.cleared_line_fills += 1;
                        touched = true;
                    }
                }
                kept_subpaths.push(sp);
            }
            shape.path.subpaths = kept_subpaths;
            if touched {
                rep.shapes_touched += 1;
            }
        }
        rep
    }

    pub fn lint(&self) -> LintSummary {
        let mut union_b = self.artboard.bounds_with_bleed();
        for ab in &self.extra_artboards {
            union_b = union_b.union(ab.bounds_with_bleed());
        }
        let bounds = Some(union_b);
        let mut summary = LintSummary::default();
        for s in &self.shapes {
            if !s.visible {
                continue;
            }
            let a = audit_path(&s.path, bounds);
            summary.self_intersections += a.self_intersections;
            summary.slivers += a.sliver_count;
            if !s.fill.is_none() && a.open_count > 0 {
                summary.open_fills += a.open_count;
                summary
                    .warnings
                    .push(format!("OPEN_FILL({}): {} open contour(s)", s.name, a.open_count));
            }
            if a.self_intersections > 0 {
                summary.warnings.push(format!(
                    "SI({}): {} self-intersection(s)",
                    s.name, a.self_intersections
                ));
            }
            if a.sliver_count > 0 {
                summary
                    .warnings
                    .push(format!("SLIVER({}): {} degenerate loop(s)", s.name, a.sliver_count));
            }
            if a.out_of_bounds {
                summary.out_of_bounds += 1;
            }
        }
        summary
    }

    /// Format the compact ~100-token spatial & topological diff (0-token-when-clean lint).
    pub fn format_diff(&self) -> String {
        let lint = self.lint();
        let total_paths: usize = self.shapes.iter().map(|s| s.path.subpaths.len()).sum();
        let closed: usize = self.shapes.iter().map(|s| s.path.closed_count()).sum();
        let open: usize = self.shapes.iter().map(|s| s.path.open_count()).sum();
        let segs: usize = self.shapes.iter().map(|s| s.path.segment_count()).sum();
        let unit = self.artboard.units.suffix();
        let status = if lint.is_clean() { "OK" } else { "LINT_FAIL" };

        let mut out = String::with_capacity(256);
        let _ = writeln!(
            out,
            "{status} artboard={}x{}{unit} shapes={} paths={total_paths} closed={closed} open={open} segs={segs} SI={} OPEN_FILL={} SLIVER={} OOB={}",
            self.artboard.width,
            self.artboard.height,
            self.shapes.len(),
            lint.self_intersections,
            lint.open_fills,
            lint.slivers,
            lint.out_of_bounds
        );
        for s in &self.shapes {
            let bb = s.path.bbox();
            if bb.is_empty() {
                continue;
            }
            let _ = writeln!(
                out,
                "  {}: bbox=[{:.2},{:.2}..{:.2},{:.2}] size=({:.2},{:.2}) area={:.2}{unit}² perim={:.2}{unit}",
                s.name,
                bb.min.x,
                bb.min.y,
                bb.max.x,
                bb.max.y,
                bb.width(),
                bb.height(),
                s.path.area(),
                s.path.perimeter()
            );
        }
        for q in &self.query_outputs {
            let _ = writeln!(out, "  query: {q}");
        }
        for w in &lint.warnings {
            let _ = writeln!(out, "  WARN: {w}");
        }
        out
    }
}
