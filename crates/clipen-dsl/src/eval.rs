//! Evaluator executing parsed `Clipen-Pipe` scripts onto a [`clipen_scene::Document`].

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};
use std::fmt;

use clipen_export::{import_ai, import_svg, trace_png, TraceOptions};
use clipen_geom::{
    arc_3pt, arc_center, arc_continue, circle, circle_3pt, circle_tan_two, conic, curve_cp,
    curve_through, ellipse, ellipse_corners, gear, line, line_bothsides, min_clearance, polygon,
    polygon_edge, polyline, rect, rect_3pt, rect_center, sketch, slot, spiral, squircle, star,
    tangent_line_circles, Affine2, Arc3PtStyle, Path2D, PolygonMode, TangentSide, Vec2,
};
use clipen_scene::{
    BlendMode, Color, CoordSystem, Document, FillRule, FreeformPoint, GradientInterp,
    GradientStop, OriginMode, Paint, Shape, StrokeAlign, StrokeStyle, Units,
};
use clipen_text::{text_box, text_on_path, text_outlines, text_strokes, TextAlign, TtfFont};
use clipen_topo::{
    array_circular, array_curve, array_dir, array_grid, blend_curves, blend_steps, boolean_op,
    brush_art, brush_calligraphic, brush_scatter, callout_leader, centermark, chamfer,
    corner_aligned_dash, dim_angle, dim_linear, dim_radial, expand_stroke, extend_by_dist,
    extend_mutual, fillet, flow, hatch, inset, join_paths, offset_curve, pucker_bloat, rebuild,
    repeat_grid, roughen, scribble_fill, separate_path, simplify, smooth, symmetry_repeat,
    transform_each, trim_path, tweak_path, variable_width_stroke, warp_path, zig_zag,
    ArrayCurveMode, ArrayCurveRot, ArrayDirMode, ArrowStyle, BlendContinuity, BooleanOp, CapStyle,
    CircularAngleMode, CornerSelector, FilletShape, FlipMode, JoinStyle, OffsetOptions,
    RebuildMode, TileType, TrimKeep, WarpAxis, WarpOptions, WarpStyle, WidthStop,
};

use crate::parser::{parse_program, Arg, BinOp, Call, Expr, ParseError, Stmt};

/// Evaluation configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct EvalOptions {
    pub strict: bool,
}

/// Errors produced during `Clipen-Pipe` parsing or evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvalError {
    Parse(ParseError),
    Runtime(String),
    StrictLintFailed(String),
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(e) => write!(f, "parse error: {e}"),
            Self::Runtime(msg) => write!(f, "eval error: {msg}"),
            Self::StrictLintFailed(msg) => write!(f, "strict lint failed: {msg}"),
        }
    }
}

impl std::error::Error for EvalError {}

impl From<ParseError> for EvalError {
    fn from(e: ParseError) -> Self {
        Self::Parse(e)
    }
}

#[derive(Debug, Clone)]
enum Val {
    Num(f64),
    Bool(bool),
    Str(String),
    Vec2(Vec2),
    List(Vec<Val>),
    Paint(Paint),
    Shape(Box<Shape>),
}

impl Val {
    fn as_num(&self) -> Result<f64, EvalError> {
        match self {
            Self::Num(v) => Ok(*v),
            other => Err(EvalError::Runtime(format!("expected number, got {other:?}"))),
        }
    }

    fn as_bool(&self) -> Result<bool, EvalError> {
        match self {
            Self::Bool(b) => Ok(*b),
            other => Err(EvalError::Runtime(format!("expected bool, got {other:?}"))),
        }
    }

    fn as_str(&self) -> Result<&str, EvalError> {
        match self {
            Self::Str(s) => Ok(s),
            other => Err(EvalError::Runtime(format!("expected string, got {other:?}"))),
        }
    }

    fn as_vec2(&self) -> Result<Vec2, EvalError> {
        match self {
            Self::Vec2(v) => Ok(*v),
            Self::List(xs) if xs.len() == 2 => Ok(Vec2::new(xs[0].as_num()?, xs[1].as_num()?)),
            other => Err(EvalError::Runtime(format!("expected (x, y), got {other:?}"))),
        }
    }

    fn as_pts(&self) -> Result<Vec<Vec2>, EvalError> {
        match self {
            Self::List(xs) => xs.iter().map(Self::as_vec2).collect(),
            Self::Vec2(v) => Ok(vec![*v]),
            other => Err(EvalError::Runtime(format!("expected list of points, got {other:?}"))),
        }
    }

    fn as_nums(&self) -> Result<Vec<f64>, EvalError> {
        match self {
            Self::List(xs) => xs.iter().map(Self::as_num).collect(),
            Self::Num(v) => Ok(vec![*v]),
            other => Err(EvalError::Runtime(format!("expected number list, got {other:?}"))),
        }
    }

    fn as_path(&self) -> Result<&Path2D, EvalError> {
        match self {
            Self::Shape(s) => Ok(&s.path),
            other => Err(EvalError::Runtime(format!("expected shape, got {other:?}"))),
        }
    }

    fn as_color(&self) -> Result<Color, EvalError> {
        self.as_color_sw(&BTreeMap::new())
    }

    fn as_color_sw(&self, swatches: &BTreeMap<String, Color>) -> Result<Color, EvalError> {
        match self {
            Self::Str(s) => {
                if let Some(name) = s.strip_prefix('$') {
                    if let Some(&c) = swatches.get(name) {
                        return Ok(c);
                    }
                }
                Color::parse(s).ok_or_else(|| EvalError::Runtime(format!("invalid color '{s}'")))
            }
            Self::Paint(Paint::Solid(c)) => Ok(*c),
            Self::List(xs) if xs.len() >= 3 => {
                let r = xs[0].as_num()?;
                let g = xs[1].as_num()?;
                let b = xs[2].as_num()?;
                let a = if xs.len() >= 4 { xs[3].as_num()? } else { 1.0 };
                Ok(Color::rgba(r, g, b, a))
            }
            other => Err(EvalError::Runtime(format!("expected color, got {other:?}"))),
        }
    }

    fn as_paint_sw(&self, swatches: &BTreeMap<String, Color>) -> Result<Paint, EvalError> {
        match self {
            Self::Paint(p) => Ok(p.clone()),
            Self::Str(s) if s.eq_ignore_ascii_case("none") => Ok(Paint::None),
            _ => Ok(Paint::Solid(self.as_color_sw(swatches)?)),
        }
    }
}

struct Env<'a> {
    doc: &'a mut Document,
    vars: BTreeMap<String, Val>,
    anon_counter: usize,
    artboard_set: bool,
    active_font: Option<TtfFont>,
}

/// Evaluate a `Clipen-Pipe` script onto `base_doc`, returning the updated [`Document`].
pub fn eval_script(
    script: &str,
    base_doc: &Document,
    opts: EvalOptions,
) -> Result<Document, EvalError> {
    let stmts = parse_program(script)?;
    let mut doc = base_doc.clone();
    doc.query_outputs.clear();

    let mut vars = BTreeMap::new();
    for s in &doc.shapes {
        vars.insert(s.name.clone(), Val::Shape(Box::new(s.clone())));
    }
    let mut env = Env {
        doc: &mut doc,
        vars,
        anon_counter: 0,
        artboard_set: false,
        active_font: None,
    };

    for stmt in stmts {
        match stmt {
            Stmt::Binding { name, stages } => {
                let mut shape = env.eval_pipeline(&name, &stages)?;
                shape.name.clone_from(&name);
                env.vars.insert(name, Val::Shape(Box::new(shape.clone())));
                env.doc.upsert_shape(shape);
            }
            Stmt::Pipeline { stages } => {
                if stages.len() == 1 && env.try_directive_or_query(&stages[0])? {
                    continue;
                }
                env.anon_counter += 1;
                let name = format!("_s{}", env.anon_counter);
                let shape = env.eval_pipeline(&name, &stages)?;
                env.doc.upsert_shape(shape);
            }
        }
    }

    if opts.strict {
        let lint = doc.lint();
        if !lint.is_clean() {
            return Err(EvalError::StrictLintFailed(lint.warnings.join("; ")));
        }
    }
    Ok(doc)
}

impl Env<'_> {
    fn try_directive_or_query(&mut self, call: &Call) -> Result<bool, EvalError> {
        let (pos, kw) = self.eval_args(&call.args)?;
        match call.name.as_str() {
            "artboard" => {
                // Supports single artboard `artboard(w=, h=, ...)` or multi-artboard
                // `artboard("mobile", w=390, h=844, at=(900, 0), bg=...)`
                let name_pos = pos.first().and_then(|v| v.as_str().ok());
                let name_kw = kw.get("name").map(Val::as_str).transpose()?;
                let num_offset = usize::from(name_pos.is_some());
                let add_extra = kw.get("add").map(Val::as_bool).transpose()?.unwrap_or(false)
                    || (self.artboard_set && (name_pos.is_some() || name_kw.is_some() || kw.contains_key("at")));

                let mut ab = if add_extra {
                    let mut next = self.doc.artboard.clone();
                    next.name = format!("Artboard {}", self.doc.extra_artboards.len() + 2);
                    next.offset = Vec2::ZERO;
                    next
                } else {
                    self.doc.artboard.clone()
                };

                if let Some(n) = name_kw.or(name_pos) {
                    n.clone_into(&mut ab.name);
                }
                if let Some(w) = kw.get("w").or_else(|| pos.get(num_offset)) {
                    ab.width = w.as_num()?;
                }
                if let Some(h) = kw.get("h").or_else(|| pos.get(num_offset + 1)) {
                    ab.height = h.as_num()?;
                }
                if let Some(at_v) = kw.get("at") {
                    ab.offset = at_v.as_vec2()?;
                }
                if let Some(u) = kw.get("units") {
                    ab.units = parse_units(u.as_str()?)?;
                }
                if let Some(b) = kw.get("bleed") {
                    ab.bleed = b.as_num()?;
                }
                if let Some(bg) = kw.get("bg").or_else(|| kw.get("background")) {
                    let s = bg.as_str()?;
                    ab.background = if s.eq_ignore_ascii_case("none") {
                        None
                    } else {
                        Some(Color::parse(s).ok_or_else(|| EvalError::Runtime(format!("invalid bg color '{s}'")))?)
                    };
                }

                if add_extra {
                    self.doc.extra_artboards.push(ab);
                } else {
                    self.doc.artboard = ab;
                    self.artboard_set = true;
                }
                Ok(true)
            }
            "font" => {
                let path_str = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("font() requires a .ttf path or 'builtin'".to_owned()))?
                    .as_str()?;
                if path_str.eq_ignore_ascii_case("builtin") || path_str.eq_ignore_ascii_case("default") {
                    self.active_font = None;
                } else {
                    let bytes = std::fs::read(path_str)
                        .map_err(|e| EvalError::Runtime(format!("failed reading font '{path_str}': {e}")))?;
                    let parsed = TtfFont::parse(bytes)
                        .map_err(|e| EvalError::Runtime(format!("invalid TrueType font '{path_str}': {e}")))?;
                    self.active_font = Some(parsed);
                }
                Ok(true)
            }
            "coords" => {
                let mode = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("coords() requires mode string".to_owned()))?
                    .as_str()?;
                self.doc.artboard.coords = match mode.to_ascii_lowercase().as_str() {
                    "illustrator" | "svg" | "y_down" => CoordSystem::Illustrator,
                    "cad" | "moi" | "forma" | "y_up" => CoordSystem::Cad,
                    other => return Err(EvalError::Runtime(format!("unknown coords '{other}'"))),
                };
                Ok(true)
            }
            "origin" => {
                let mode = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("origin() requires mode string".to_owned()))?
                    .as_str()?;
                self.doc.artboard.origin = match mode.to_ascii_lowercase().as_str() {
                    "top_left" | "corner" => OriginMode::TopLeft,
                    "center" | "centered" => OriginMode::Center,
                    other => return Err(EvalError::Runtime(format!("unknown origin '{other}'"))),
                };
                Ok(true)
            }
            "units" => {
                let u = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("units() requires unit string".to_owned()))?
                    .as_str()?;
                self.doc.artboard.units = parse_units(u)?;
                Ok(true)
            }
            "seed" => {
                let s = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("seed() requires number".to_owned()))?
                    .as_num()?;
                self.doc.seed = s.max(0.0) as u64;
                Ok(true)
            }
            "layer" => {
                let name = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("layer() requires name".to_owned()))?
                    .as_str()?;
                name.clone_into(&mut self.doc.active_layer);
                Ok(true)
            }
            "swatch" => {
                let name = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("swatch(name, color) requires name".to_owned()))?
                    .as_str()?;
                let color = pos
                    .get(1)
                    .ok_or_else(|| EvalError::Runtime("swatch(name, color) requires color".to_owned()))?
                    .as_color()?;
                self.doc.swatches.insert(name.to_owned(), color);
                self.vars.insert(name.to_owned(), Val::Paint(Paint::Solid(color)));
                Ok(true)
            }
            "clearance" => {
                let a = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("clearance(a, b) needs 2 shapes".to_owned()))?
                    .as_path()?;
                let b = pos
                    .get(1)
                    .ok_or_else(|| EvalError::Runtime("clearance(a, b) needs 2 shapes".to_owned()))?
                    .as_path()?;
                let d = min_clearance(a, b);
                let unit = self.doc.artboard.units.suffix();
                self.doc.query_outputs.push(format!("clearance={d:.4}{unit}"));
                Ok(true)
            }
            "area" => {
                let a = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("area(a) needs shape".to_owned()))?
                    .as_path()?;
                let unit = self.doc.artboard.units.suffix();
                self.doc.query_outputs.push(format!("area={:.4}{unit}²", a.area()));
                Ok(true)
            }
            "length" => {
                let a = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("length(a) needs shape".to_owned()))?
                    .as_path()?;
                let unit = self.doc.artboard.units.suffix();
                self.doc.query_outputs.push(format!("length={:.4}{unit}", a.perimeter()));
                Ok(true)
            }
            "bbox" => {
                let a = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("bbox(a) needs shape".to_owned()))?
                    .as_path()?;
                let b = a.bbox();
                self.doc.query_outputs.push(format!(
                    "bbox=[{:.3},{:.3}..{:.3},{:.3}] size=({:.3},{:.3})",
                    b.min.x, b.min.y, b.max.x, b.max.y, b.width(), b.height()
                ));
                Ok(true)
            }
            "contrast" => {
                let c1 = pos
                    .first()
                    .ok_or_else(|| EvalError::Runtime("contrast(c1, c2) needs 2 colors".to_owned()))?
                    .as_color()?;
                let c2 = pos
                    .get(1)
                    .ok_or_else(|| EvalError::Runtime("contrast(c1, c2) needs 2 colors".to_owned()))?
                    .as_color()?;
                let ratio = c1.contrast_ratio(c2);
                let grade = if ratio >= 7.0 {
                    "AAA"
                } else if ratio >= 4.5 {
                    "AA"
                } else if ratio >= 3.0 {
                    "AA-large"
                } else {
                    "FAIL"
                };
                self.doc.query_outputs.push(format!("contrast={ratio:.2}:1 ({grade})"));
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn eval_pipeline(&mut self, name: &str, stages: &[Call]) -> Result<Shape, EvalError> {
        let Some((first, rest)) = stages.split_first() else {
            return Err(EvalError::Runtime("empty pipeline".to_owned()));
        };
        let mut shape = self.eval_source(name, first)?;
        shape.layer.clone_from(&self.doc.active_layer);
        for stage in rest {
            shape = self.eval_op(shape, stage)?;
        }
        Ok(shape)
    }

    fn eval_source(&mut self, name: &str, call: &Call) -> Result<Shape, EvalError> {
        if call.name == "__ref" {
            let v = self.eval_expr(&call.args[0].expr)?;
            return match v {
                Val::Shape(mut s) => {
                    name.clone_into(&mut s.name);
                    Ok(*s)
                }
                other => Err(EvalError::Runtime(format!("expected shape reference, got {other:?}"))),
            };
        }
        let (pos, kw) = self.eval_args(&call.args)?;
        let at_pts = extract_at_list(&kw)?;

        let build_single = |at: Vec2| -> Result<Path2D, EvalError> {
            match call.name.as_str() {
                "line" => {
                    let p0 = pos.first().ok_or_else(|| req("line", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("line", "p1"))?.as_vec2()?;
                    let both = kw.get("bothsides").map(Val::as_bool).transpose()?.unwrap_or(false);
                    Ok(if both {
                        line_bothsides(p0, p1)
                    } else {
                        line(p0, p1)
                    })
                }
                "polyline" => {
                    let pts = pos.first().ok_or_else(|| req("polyline", "pts"))?.as_pts()?;
                    let closed = kw.get("closed").map(Val::as_bool).transpose()?.unwrap_or(false);
                    Ok(polyline(&pts, closed))
                }
                "curve_cp" => {
                    let pts = pos.first().ok_or_else(|| req("curve_cp", "pts"))?.as_pts()?;
                    let deg = kw.get("deg").map(Val::as_num).transpose()?.unwrap_or(3.0) as usize;
                    let closed = kw.get("closed").map(Val::as_bool).transpose()?.unwrap_or(false);
                    let corners: Option<Vec<usize>> = kw
                        .get("corners")
                        .map(|v| Ok::<_, EvalError>(v.as_nums()?.into_iter().map(|x| x as usize).collect()))
                        .transpose()?;
                    Ok(curve_cp(&pts, deg, corners.as_deref(), closed))
                }
                "curve_through" => {
                    let pts = pos.first().ok_or_else(|| req("curve_through", "pts"))?.as_pts()?;
                    let closed = kw.get("closed").map(Val::as_bool).transpose()?.unwrap_or(false);
                    let corners: Option<Vec<usize>> = kw
                        .get("corners")
                        .map(|v| Ok::<_, EvalError>(v.as_nums()?.into_iter().map(|x| x as usize).collect()))
                        .transpose()?;
                    Ok(curve_through(&pts, corners.as_deref(), closed))
                }
                "sketch" => {
                    let pts = pos.first().ok_or_else(|| req("sketch", "pts"))?.as_pts()?;
                    let tol = kw.get("tol").map(Val::as_num).transpose()?.unwrap_or(0.5);
                    let closed = kw.get("closed").map(Val::as_bool).transpose()?.unwrap_or(false);
                    Ok(sketch(&pts, tol, closed))
                }
                "rect" => {
                    let w = kw.get("w").or_else(|| pos.first()).ok_or_else(|| req("rect", "w"))?.as_num()?;
                    let h = kw.get("h").or_else(|| pos.get(1)).ok_or_else(|| req("rect", "h"))?.as_num()?;
                    let r = kw.get("r").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(0.0);
                    Ok(rect(at, w, h, r))
                }
                "rect_center" => {
                    let w = kw.get("w").or_else(|| pos.first()).ok_or_else(|| req("rect_center", "w"))?.as_num()?;
                    let h = kw.get("h").or_else(|| pos.get(1)).ok_or_else(|| req("rect_center", "h"))?.as_num()?;
                    let r = kw.get("r").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(0.0);
                    Ok(rect_center(at, w, h, r))
                }
                "rect_3pt" => {
                    let p0 = pos.first().ok_or_else(|| req("rect_3pt", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("rect_3pt", "p1"))?.as_vec2()?;
                    let h = pos.get(2).ok_or_else(|| req("rect_3pt", "h"))?.as_num()?;
                    let r = kw.get("r").map(Val::as_num).transpose()?.unwrap_or(0.0);
                    Ok(rect_3pt(p0, p1, h, r))
                }
                "squircle" => {
                    let w = kw.get("w").or_else(|| pos.first()).ok_or_else(|| req("squircle", "w"))?.as_num()?;
                    let h = kw.get("h").or_else(|| pos.get(1)).ok_or_else(|| req("squircle", "h"))?.as_num()?;
                    let n = kw.get("n").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(4.0);
                    Ok(squircle(at, w, h, n))
                }
                "poly" => {
                    let sides = kw.get("sides").or_else(|| pos.first()).ok_or_else(|| req("poly", "sides"))?.as_num()? as usize;
                    let r = kw.get("r").or_else(|| pos.get(1)).ok_or_else(|| req("poly", "r"))?.as_num()?;
                    let mode = match kw.get("mode").map(Val::as_str).transpose()?.unwrap_or("inscribed") {
                        "circumscribed" => PolygonMode::Circumscribed,
                        _ => PolygonMode::Inscribed,
                    };
                    let rot = kw.get("rot").map(Val::as_num).transpose()?.unwrap_or(0.0).to_radians();
                    Ok(polygon(at, r, sides, mode, rot))
                }
                "poly_edge" => {
                    let p0 = pos.first().ok_or_else(|| req("poly_edge", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("poly_edge", "p1"))?.as_vec2()?;
                    let sides = kw.get("sides").or_else(|| pos.get(2)).ok_or_else(|| req("poly_edge", "sides"))?.as_num()? as usize;
                    let flip = kw.get("flip").map(Val::as_bool).transpose()?.unwrap_or(false);
                    Ok(polygon_edge(p0, p1, sides, flip))
                }
                "star" => {
                    let pts = kw.get("points").or_else(|| pos.first()).ok_or_else(|| req("star", "points"))?.as_num()? as usize;
                    let ro = kw.get("r_outer").or_else(|| pos.get(1)).ok_or_else(|| req("star", "r_outer"))?.as_num()?;
                    let ri = kw.get("r_inner").or_else(|| pos.get(2)).map(Val::as_num).transpose()?;
                    let rot = kw.get("rot").map(Val::as_num).transpose()?.unwrap_or(0.0).to_radians();
                    Ok(star(at, pts, ro, ri, rot))
                }
                "circle" => {
                    let r = if let Some(v) = kw.get("r").or_else(|| pos.first()) {
                        v.as_num()?
                    } else if let Some(d) = kw.get("d") {
                        d.as_num()? * 0.5
                    } else if let Some(c) = kw.get("circumf") {
                        c.as_num()? / TAU
                    } else {
                        return Err(req("circle", "r, d, or circumf"));
                    };
                    Ok(circle(at, r))
                }
                "circle_3pt" => {
                    let p1 = pos.first().ok_or_else(|| req("circle_3pt", "p1"))?.as_vec2()?;
                    let p2 = pos.get(1).ok_or_else(|| req("circle_3pt", "p2"))?.as_vec2()?;
                    let p3 = pos.get(2).ok_or_else(|| req("circle_3pt", "p3"))?.as_vec2()?;
                    circle_3pt(p1, p2, p3).ok_or_else(|| EvalError::Runtime("circle_3pt: collinear points".to_owned()))
                }
                "circle_tan" => {
                    let c1 = pos.first().ok_or_else(|| req("circle_tan", "c1"))?.as_vec2()?;
                    let r1 = pos.get(1).ok_or_else(|| req("circle_tan", "r1"))?.as_num()?;
                    let c2 = pos.get(2).ok_or_else(|| req("circle_tan", "c2"))?.as_vec2()?;
                    let r2 = pos.get(3).ok_or_else(|| req("circle_tan", "r2"))?.as_num()?;
                    let r = pos.get(4).ok_or_else(|| req("circle_tan", "r"))?.as_num()?;
                    let side = kw.get("side").map(Val::as_vec2).transpose()?.unwrap_or(Vec2::new(0.0, -1e6));
                    circle_tan_two(c1, r1, c2, r2, r, side)
                        .ok_or_else(|| EvalError::Runtime("circle_tan: no tangent solution".to_owned()))
                }
                "arc" => {
                    let center = kw.get("center").map(Val::as_vec2).transpose()?.unwrap_or(at);
                    let r = kw.get("r").or_else(|| pos.first()).map(Val::as_num).transpose()?;
                    let rx = kw.get("rx").map(Val::as_num).transpose()?.or(r).ok_or_else(|| req("arc", "r or rx"))?;
                    let ry = kw.get("ry").map(Val::as_num).transpose()?.unwrap_or(rx);
                    let start = kw.get("start").map(Val::as_num).transpose()?.unwrap_or(0.0).to_radians();
                    let sweep = if let Some(sw) = kw.get("sweep") {
                        sw.as_num()?.to_radians()
                    } else if let Some(en) = kw.get("end") {
                        en.as_num()?.to_radians() - start
                    } else if let Some(len) = kw.get("length") {
                        len.as_num()? / rx.max(1e-9)
                    } else {
                        PI
                    };
                    let rot = kw.get("rot").map(Val::as_num).transpose()?.unwrap_or(0.0).to_radians();
                    Ok(arc_center(center, rx, ry, rot, start, sweep))
                }
                "arc_3pt" => {
                    let p1 = pos.first().ok_or_else(|| req("arc_3pt", "p1"))?.as_vec2()?;
                    let p2 = pos.get(1).ok_or_else(|| req("arc_3pt", "p2"))?.as_vec2()?;
                    let p3 = pos.get(2).ok_or_else(|| req("arc_3pt", "p3"))?.as_vec2()?;
                    let style = match kw.get("style").map(Val::as_str).transpose()?.unwrap_or("start_on_end") {
                        "start_end_on" => Arc3PtStyle::StartEndOn,
                        _ => Arc3PtStyle::StartOnEnd,
                    };
                    arc_3pt(p1, p2, p3, style).ok_or_else(|| EvalError::Runtime("arc_3pt failed".to_owned()))
                }
                "arc_cont" => {
                    let p0 = pos.first().ok_or_else(|| req("arc_cont", "start"))?.as_vec2()?;
                    let tan = pos.get(1).ok_or_else(|| req("arc_cont", "tan"))?.as_vec2()?;
                    let p1 = pos.get(2).ok_or_else(|| req("arc_cont", "end"))?.as_vec2()?;
                    Ok(arc_continue(p0, tan, p1))
                }
                "ellipse" => {
                    let rx = kw.get("rx").or_else(|| pos.first()).ok_or_else(|| req("ellipse", "rx"))?.as_num()?;
                    let ry = kw.get("ry").or_else(|| pos.get(1)).ok_or_else(|| req("ellipse", "ry"))?.as_num()?;
                    let rot = kw.get("rot").map(Val::as_num).transpose()?.unwrap_or(0.0).to_radians();
                    Ok(ellipse(at, rx, ry, rot))
                }
                "ellipse_corners" => {
                    let p0 = pos.first().ok_or_else(|| req("ellipse_corners", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("ellipse_corners", "p1"))?.as_vec2()?;
                    Ok(ellipse_corners(p0, p1))
                }
                "conic" => {
                    let p0 = pos.first().ok_or_else(|| req("conic", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("conic", "p1"))?.as_vec2()?;
                    let apex = pos.get(2).ok_or_else(|| req("conic", "apex"))?.as_vec2()?;
                    let rho = kw.get("rho").or_else(|| pos.get(3)).map(Val::as_num).transpose()?.unwrap_or(0.5);
                    Ok(conic(p0, p1, apex, rho))
                }
                "spiral" => {
                    let r0 = kw.get("r0").or_else(|| pos.first()).ok_or_else(|| req("spiral", "r0"))?.as_num()?;
                    let r1 = kw.get("r1").or_else(|| pos.get(1)).ok_or_else(|| req("spiral", "r1"))?.as_num()?;
                    let turns = kw.get("turns").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(3.0);
                    let rev = kw.get("reverse").map(Val::as_bool).transpose()?.unwrap_or(false);
                    Ok(spiral(at, r0, r1, turns, rev))
                }
                "gear" => {
                    let teeth = kw.get("teeth").or_else(|| pos.first()).ok_or_else(|| req("gear", "teeth"))?.as_num()? as usize;
                    let module = kw.get("module").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(2.0);
                    let pressure = kw.get("pressure").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(20.0);
                    Ok(gear(at, teeth, module, pressure))
                }
                "text" => {
                    let txt = pos.first().ok_or_else(|| req("text", "string"))?.as_str()?;
                    let size = kw.get("size").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(24.0);
                    let tracking = kw.get("tracking").map(Val::as_num).transpose()?.unwrap_or(0.0);
                    let outlines = kw.get("outlines").map(Val::as_bool).transpose()?.unwrap_or(false);
                    let weight = kw.get("weight").map(Val::as_num).transpose()?.unwrap_or(1.0);
                    let align = match kw.get("align").map(Val::as_str).transpose()?.unwrap_or("left") {
                        "center" => TextAlign::Center,
                        "right" => TextAlign::Right,
                        _ => TextAlign::Left,
                    };
                    if let Some(ttf) = &self.active_font {
                        ttf.layout_text_aligned(txt, at, size, tracking, align)
                            .map_err(|e| EvalError::Runtime(format!("font layout error: {e}")))
                    } else if outlines {
                        Ok(text_outlines(txt, at, size, tracking, weight, align))
                    } else {
                        Ok(text_strokes(txt, at, size, tracking, align))
                    }
                }
                "text_box" => {
                    let txt = pos.first().ok_or_else(|| req("text_box", "string"))?.as_str()?;
                    let width = kw.get("w").or_else(|| kw.get("width")).or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(160.0);
                    let size = kw.get("size").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(14.0);
                    let leading = kw.get("leading").map(Val::as_num).transpose()?.unwrap_or(1.35);
                    let tracking = kw.get("tracking").map(Val::as_num).transpose()?.unwrap_or(0.0);
                    let outlines = kw.get("outlines").map(Val::as_bool).transpose()?.unwrap_or(true);
                    let weight = kw.get("weight").map(Val::as_num).transpose()?.unwrap_or(1.0);
                    let align = match kw.get("align").map(Val::as_str).transpose()?.unwrap_or("left") {
                        "center" => TextAlign::Center,
                        "right" => TextAlign::Right,
                        _ => TextAlign::Left,
                    };
                    let y_down = self.doc.artboard.coords == CoordSystem::Illustrator;
                    Ok(text_box(
                        txt,
                        at,
                        width,
                        size,
                        leading,
                        tracking,
                        align,
                        outlines,
                        weight,
                        y_down,
                        self.active_font.as_ref(),
                    ))
                }
                "text_on_path" => {
                    let txt = pos.first().ok_or_else(|| req("text_on_path", "string"))?.as_str()?;
                    let curve = pos.get(1).ok_or_else(|| req("text_on_path", "curve"))?.as_path()?;
                    let size = kw.get("size").map(Val::as_num).transpose()?.unwrap_or(18.0);
                    let tracking = kw.get("tracking").map(Val::as_num).transpose()?.unwrap_or(0.0);
                    let outlines = kw.get("outlines").map(Val::as_bool).transpose()?.unwrap_or(false);
                    let rigid = kw.get("rigid").map(Val::as_bool).transpose()?.unwrap_or(true);
                    if let Some(ttf) = &self.active_font {
                        ttf.layout_text_on_path(txt, curve, size, tracking, rigid)
                            .map_err(|e| EvalError::Runtime(format!("font path layout error: {e}")))
                    } else {
                        Ok(text_on_path(txt, curve, size, tracking, outlines, rigid))
                    }
                }
                "dim_linear" => {
                    let p0 = pos.first().ok_or_else(|| req("dim_linear", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("dim_linear", "p1"))?.as_vec2()?;
                    let offset = kw.get("offset").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(-14.0);
                    let arrow = kw.get("arrow").map(Val::as_num).transpose()?.unwrap_or(3.5);
                    let text_size = kw.get("size").map(Val::as_num).transpose()?.unwrap_or(7.0);
                    let (mut dim_path, lbl_pos, dist) = dim_linear(p0, p1, offset, arrow);
                    let unit = self.doc.artboard.units.suffix();
                    let label = format!("{dist:.1}{unit}");
                    dim_path.extend(text_strokes(&label, lbl_pos, text_size, 0.4, TextAlign::Center));
                    Ok(dim_path)
                }
                "slot" => {
                    let p0 = pos.first().ok_or_else(|| req("slot", "p0"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("slot", "p1"))?.as_vec2()?;
                    let w = kw
                        .get("w")
                        .or_else(|| kw.get("width"))
                        .or_else(|| pos.get(2))
                        .ok_or_else(|| req("slot", "width"))?
                        .as_num()?;
                    Ok(slot(p0, p1, w))
                }
                "tangent_line" => {
                    let c1 = pos.first().ok_or_else(|| req("tangent_line", "c1"))?.as_vec2()?;
                    let r1 = pos.get(1).ok_or_else(|| req("tangent_line", "r1"))?.as_num()?;
                    let c2 = pos.get(2).ok_or_else(|| req("tangent_line", "c2"))?.as_vec2()?;
                    let r2 = pos.get(3).ok_or_else(|| req("tangent_line", "r2"))?.as_num()?;
                    let side = match kw
                        .get("side")
                        .or_else(|| pos.get(4))
                        .map(Val::as_str)
                        .transpose()?
                        .unwrap_or("left")
                    {
                        "right" | "outer_right" => TangentSide::OuterRight,
                        "cross_left" | "inner_left" => TangentSide::InnerLeft,
                        "cross_right" | "inner_right" => TangentSide::InnerRight,
                        _ => TangentSide::OuterLeft,
                    };
                    tangent_line_circles(c1, r1, c2, r2, side)
                        .ok_or_else(|| EvalError::Runtime("no real common tangent between circles".to_owned()))
                }
                "centermark" => {
                    let center = kw
                        .get("center")
                        .or_else(|| pos.first())
                        .map(Val::as_vec2)
                        .transpose()?
                        .unwrap_or(at);
                    let r = kw
                        .get("r")
                        .or_else(|| pos.get(1))
                        .ok_or_else(|| req("centermark", "r"))?
                        .as_num()?;
                    let ext = kw.get("ext").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(3.0);
                    Ok(centermark(center, r, ext))
                }
                "callout" => {
                    let txt = pos.first().ok_or_else(|| req("callout", "text"))?.as_str()?;
                    let target = kw
                        .get("target")
                        .or_else(|| kw.get("to"))
                        .or_else(|| pos.get(1))
                        .map(Val::as_vec2)
                        .transpose()?
                        .unwrap_or(at);
                    let elbow = kw
                        .get("elbow")
                        .or_else(|| kw.get("leader"))
                        .or_else(|| pos.get(2))
                        .map(Val::as_vec2)
                        .transpose()?
                        .unwrap_or(target + Vec2::new(14.0, -14.0));
                    let shoulder = kw
                        .get("shoulder")
                        .map(Val::as_num)
                        .transpose()?
                        .unwrap_or_else(|| if elbow.x >= target.x { 22.0 } else { -22.0 });
                    let arrow = kw.get("arrow").map(Val::as_num).transpose()?.unwrap_or(3.2);
                    let text_size = kw.get("size").map(Val::as_num).transpose()?.unwrap_or(5.5);
                    let (mut p, lbl_pos) = callout_leader(target, elbow, shoulder, arrow);
                    p.extend(text_strokes(txt, lbl_pos, text_size, 0.4, TextAlign::Center));
                    Ok(p)
                }
                "dim_radial" | "dim_diameter" => {
                    let is_diam = call.name == "dim_diameter";
                    let center = kw
                        .get("center")
                        .or_else(|| pos.first())
                        .map(Val::as_vec2)
                        .transpose()?
                        .unwrap_or(at);
                    let r = kw
                        .get("r")
                        .or_else(|| pos.get(1))
                        .ok_or_else(|| req(&call.name, "r"))?
                        .as_num()?;
                    let angle = kw
                        .get("angle")
                        .or_else(|| pos.get(2))
                        .map(Val::as_num)
                        .transpose()?
                        .unwrap_or(-45.0);
                    let arrow = kw.get("arrow").map(Val::as_num).transpose()?.unwrap_or(3.2);
                    let text_size = kw.get("size").map(Val::as_num).transpose()?.unwrap_or(5.5);
                    let (mut p, lbl_pos, val) = dim_radial(center, r, angle, arrow, is_diam);
                    let prefix = if is_diam { "D" } else { "R" };
                    let label = format!("{prefix}{val:.1}");
                    p.extend(text_strokes(&label, lbl_pos, text_size, 0.4, TextAlign::Center));
                    Ok(p)
                }
                "dim_angle" => {
                    let vertex = pos.first().ok_or_else(|| req("dim_angle", "vertex"))?.as_vec2()?;
                    let p1 = pos.get(1).ok_or_else(|| req("dim_angle", "p1"))?.as_vec2()?;
                    let p2 = pos.get(2).ok_or_else(|| req("dim_angle", "p2"))?.as_vec2()?;
                    let r = kw.get("r").or_else(|| pos.get(3)).map(Val::as_num).transpose()?.unwrap_or(22.0);
                    let arrow = kw.get("arrow").map(Val::as_num).transpose()?.unwrap_or(3.0);
                    let text_size = kw.get("size").map(Val::as_num).transpose()?.unwrap_or(5.5);
                    let (mut p, lbl_pos, deg) = dim_angle(vertex, p1, p2, r, arrow);
                    let label = format!("{deg:.1} DEG");
                    p.extend(text_strokes(&label, lbl_pos, text_size, 0.4, TextAlign::Center));
                    Ok(p)
                }
                "load" => {
                    let path_str = pos.first().ok_or_else(|| req("load", "path"))?.as_str()?;
                    let bytes = std::fs::read(path_str)
                        .map_err(|e| EvalError::Runtime(format!("failed reading '{path_str}': {e}")))?;
                    let is_svg = path_str.to_ascii_lowercase().ends_with(".svg")
                        || bytes.iter().take(256).any(|&b| b == b'<')
                            && String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).contains("<svg");
                    let imported = if is_svg {
                        let s = String::from_utf8_lossy(&bytes);
                        import_svg(&s).map_err(|e| EvalError::Runtime(format!("failed importing '{path_str}': {e}")))?
                    } else {
                        import_ai(&bytes).map_err(|e| EvalError::Runtime(format!("failed importing '{path_str}': {e}")))?
                    };
                    let mut merged = Path2D::default();
                    for s in imported.shapes {
                        merged.extend(s.path);
                    }
                    Ok(merged.transform(Affine2::translate(at.x, at.y)))
                }
                "trace" => {
                    let path_str = pos.first().ok_or_else(|| req("trace", "path"))?.as_str()?;
                    let colors = kw.get("colors").map(Val::as_num).transpose()?.unwrap_or(4.0) as usize;
                    let tol = kw.get("tol").map(Val::as_num).transpose()?.unwrap_or(1.4);
                    let bytes = std::fs::read(path_str)
                        .map_err(|e| EvalError::Runtime(format!("failed reading '{path_str}': {e}")))?;
                    let traced = trace_png(
                        &bytes,
                        TraceOptions {
                            colors: colors.clamp(1, 16),
                            tol: tol.max(0.25),
                            ..TraceOptions::default()
                        },
                    )
                    .map_err(|e| EvalError::Runtime(format!("failed tracing '{path_str}': {e}")))?;
                    let mut merged = Path2D::default();
                    for s in traced.shapes {
                        merged.extend(s.path);
                    }
                    Ok(merged.transform(Affine2::translate(at.x, at.y)))
                }
                other => Err(EvalError::Runtime(format!("unknown primitive stage '{other}'"))),
            }
        };

        let mut combined = Path2D::default();
        for at in at_pts {
            combined.extend(build_single(at)?);
        }
        Ok(Shape::new(name, combined))
    }

    fn eval_op(&mut self, mut shape: Shape, call: &Call) -> Result<Shape, EvalError> {
        let (pos, kw) = self.eval_args(&call.args)?;
        match call.name.as_str() {
            "union" | "diff" | "minus_back" | "intersect" | "xor" | "merge" | "crop" | "outline_edges" => {
                let op = match call.name.as_str() {
                    "union" => BooleanOp::Union,
                    "diff" => BooleanOp::Diff,
                    "minus_back" => BooleanOp::MinusBack,
                    "intersect" => BooleanOp::Intersect,
                    "xor" => BooleanOp::Xor,
                    "crop" => BooleanOp::Crop,
                    "outline_edges" => BooleanOp::OutlineEdges,
                    _ => BooleanOp::Merge,
                };
                let other_path = pos.first().ok_or_else(|| req(&call.name, "other"))?.as_path()?;
                if kw.contains_key("at") {
                    let pts = extract_at_list(&kw)?;
                    let c = other_path.bbox().center();
                    for p in pts {
                        let shifted = other_path.transform(Affine2::translate(p.x - c.x, p.y - c.y));
                        shape.path = boolean_op(&shape.path, &shifted, op);
                    }
                } else {
                    shape.path = boolean_op(&shape.path, other_path, op);
                }
            }
            "fillet" => {
                let (sel, r) = if pos.len() >= 2 {
                    (parse_corner_sel(pos[0].as_str()?), pos[1].as_num()?)
                } else if let Some(first) = pos.first() {
                    match first {
                        Val::Num(r) => (CornerSelector::All, *r),
                        Val::Str(s) => (
                            parse_corner_sel(s),
                            kw.get("r").ok_or_else(|| req("fillet", "r"))?.as_num()?,
                        ),
                        _ => return Err(req("fillet", "radius")),
                    }
                } else {
                    (
                        CornerSelector::All,
                        kw.get("r").ok_or_else(|| req("fillet", "r"))?.as_num()?,
                    )
                };
                let shape_mode = match kw.get("shape").or_else(|| kw.get("mode")).map(Val::as_str).transpose()?.unwrap_or("circular") {
                    "const_dist" | "constant_distance" => FilletShape::ConstantDistance,
                    "g1" => FilletShape::G1,
                    "g2" => FilletShape::G2,
                    "g3" => FilletShape::G3,
                    "inverted" | "inverted_round" | "scoop" => FilletShape::InvertedRound,
                    _ => FilletShape::Circular,
                };
                let bulge = kw.get("bulge").map(Val::as_num).transpose()?.unwrap_or(1.0);
                shape.path = fillet(&shape.path, sel, r, shape_mode, bulge);
            }
            "chamfer" => {
                let (sel, d1, d2) = match pos.as_slice() {
                    [Val::Str(s), Val::Num(a), Val::Num(b)] => (parse_corner_sel(s), *a, *b),
                    [Val::Str(s), Val::Num(a)] => (parse_corner_sel(s), *a, *a),
                    [Val::Num(a), Val::Num(b)] => (CornerSelector::All, *a, *b),
                    [Val::Num(a)] => (CornerSelector::All, *a, *a),
                    _ => {
                        let d1 = kw.get("d1").ok_or_else(|| req("chamfer", "d1"))?.as_num()?;
                        let d2 = kw.get("d2").map(Val::as_num).transpose()?.unwrap_or(d1);
                        (CornerSelector::All, d1, d2)
                    }
                };
                shape.path = chamfer(&shape.path, sel, d1, d2);
            }
            "blend" => {
                let other = pos.first().ok_or_else(|| req("blend", "other"))?.as_path()?;
                let cont = match kw.get("cont").map(Val::as_str).transpose()?.unwrap_or("g2") {
                    "g1" => BlendContinuity::G1,
                    "g3" => BlendContinuity::G3,
                    _ => BlendContinuity::G2,
                };
                let bulge = kw.get("bulge").map(Val::as_num).transpose()?.unwrap_or(1.0);
                shape.path = blend_curves(&shape.path, other, cont, bulge);
            }
            "blend_steps" => {
                let other = pos.first().ok_or_else(|| req("blend_steps", "other"))?.as_path()?;
                let steps = kw.get("steps").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(5.0) as usize;
                let mut combined = shape.path.clone();
                for mid in blend_steps(&shape.path, other, steps) {
                    combined.extend(mid);
                }
                combined.extend(other.clone());
                shape.path = combined;
            }
            "offset" => {
                let d = kw.get("d").or_else(|| pos.first()).ok_or_else(|| req("offset", "d"))?.as_num()?;
                let join = parse_join(kw.get("join").map(Val::as_str).transpose()?.unwrap_or("round"));
                let cap = parse_cap(kw.get("cap").map(Val::as_str).transpose()?.unwrap_or("round"));
                let trim_self = kw.get("trim").map(Val::as_bool).transpose()?.unwrap_or(true);
                let both_sides = kw.get("bothsides").map(Val::as_bool).transpose()?.unwrap_or(false);
                let cap_ends = kw.get("capends").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.path = offset_curve(
                    &shape.path,
                    d,
                    OffsetOptions {
                        join,
                        cap,
                        miter_limit: 4.0,
                        trim_self,
                        both_sides,
                        cap_ends,
                    },
                );
            }
            "inset" => {
                let d = kw.get("d").or_else(|| pos.first()).ok_or_else(|| req("inset", "d"))?.as_num()?;
                let join = parse_join(kw.get("join").map(Val::as_str).transpose()?.unwrap_or("round"));
                shape.path = inset(&shape.path, d, join);
            }
            "expand_stroke" => {
                let w = kw
                    .get("w")
                    .or_else(|| kw.get("width"))
                    .or_else(|| pos.first())
                    .map(Val::as_num)
                    .transpose()?
                    .unwrap_or_else(|| shape.stroke.as_ref().map_or(2.0, |s| s.width));
                let cap = parse_cap(kw.get("cap").map(Val::as_str).transpose()?.unwrap_or("round"));
                let join = parse_join(kw.get("join").map(Val::as_str).transpose()?.unwrap_or("round"));
                let dash = kw.get("dash").map(Val::as_nums).transpose()?.unwrap_or_default();
                shape.path = expand_stroke(&shape.path, w, cap, join, 4.0, &dash);
            }
            "trim" => {
                let cutters = pos.first().ok_or_else(|| req("trim", "cutters"))?.as_path()?;
                let keep = match kw.get("keep").map(Val::as_str).transpose()?.unwrap_or("all") {
                    "even" => TrimKeep::Even,
                    "odd" => TrimKeep::Odd,
                    "longest" => TrimKeep::Longest,
                    _ => TrimKeep::All,
                };
                shape.path = trim_path(&shape.path, cutters, keep);
            }
            "extend" => {
                if let Some(mutual) = kw.get("mutual") {
                    shape.path = extend_mutual(&shape.path, mutual.as_path()?);
                } else {
                    let dist = kw.get("dist").or_else(|| pos.first()).ok_or_else(|| req("extend", "dist or mutual"))?.as_num()?;
                    let both = kw.get("both").map(Val::as_bool).transpose()?.unwrap_or(false);
                    shape.path = extend_by_dist(&shape.path, dist, both);
                }
            }
            "join" => {
                let tol = kw.get("tol").map(Val::as_num).transpose()?.unwrap_or(0.01);
                let mut list = vec![shape.path.clone()];
                for p in &pos {
                    list.push(p.as_path()?.clone());
                }
                shape.path = join_paths(&list, tol);
            }
            "separate" => {
                shape.path = separate_path(&shape.path);
            }
            "rebuild" => {
                let mode = if let Some(n) = kw.get("points") {
                    RebuildMode::NumPoints {
                        count: n.as_num()? as usize,
                        keep_corners: kw.get("keep_corners").map(Val::as_bool).transpose()?.unwrap_or(true),
                    }
                } else if let Some(ba) = kw.get("break_angle") {
                    RebuildMode::Endpoints {
                        break_angle_deg: ba.as_num()?,
                    }
                } else {
                    let tol = kw.get("tol").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(0.2);
                    RebuildMode::Refit { tol }
                };
                shape.path = rebuild(&shape.path, mode);
            }
            "flow" => {
                let base = pos.first().ok_or_else(|| req("flow", "base"))?.as_path()?;
                let target = pos.get(1).ok_or_else(|| req("flow", "target"))?.as_path()?;
                let stretch = kw.get("stretch").map(Val::as_bool).transpose()?.unwrap_or(true);
                let rigid = kw.get("rigid").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.path = flow(&shape.path, base, target, stretch, rigid);
            }
            "array_grid" => {
                let nx = pos.first().ok_or_else(|| req("array_grid", "nx"))?.as_num()? as usize;
                let ny = pos.get(1).ok_or_else(|| req("array_grid", "ny"))?.as_num()? as usize;
                let dx = pos.get(2).ok_or_else(|| req("array_grid", "dx"))?.as_num()?;
                let dy = pos.get(3).ok_or_else(|| req("array_grid", "dy"))?.as_num()?;
                shape.path = array_grid(&shape.path, nx, ny, dx, dy);
            }
            "array_dir" => {
                let dx = pos.first().ok_or_else(|| req("array_dir", "dx"))?.as_num()?;
                let dy = pos.get(1).ok_or_else(|| req("array_dir", "dy"))?.as_num()?;
                let n = pos.get(2).ok_or_else(|| req("array_dir", "n"))?.as_num()? as usize;
                let mode = match kw.get("mode").map(Val::as_str).transpose()?.unwrap_or("offset_count") {
                    "extent_count" => ArrayDirMode::ExtentCount,
                    "offset_extent" => ArrayDirMode::OffsetExtent,
                    _ => ArrayDirMode::OffsetCount,
                };
                shape.path = array_dir(&shape.path, Vec2::new(dx, dy), n, mode);
            }
            "array_circular" => {
                let n = kw.get("n").or_else(|| pos.first()).ok_or_else(|| req("array_circular", "n"))?.as_num()? as usize;
                let center = kw.get("center").map(Val::as_vec2).transpose()?.unwrap_or(Vec2::ZERO);
                let angle = kw.get("angle").map(Val::as_num).transpose()?.unwrap_or(360.0);
                let radial_step = kw.get("radial_step").map(Val::as_num).transpose()?.unwrap_or(0.0);
                let mode = match kw.get("mode").map(Val::as_str).transpose()?.unwrap_or("fill") {
                    "step" => CircularAngleMode::StepAngle,
                    _ => CircularAngleMode::FillAngle,
                };
                let rotate = kw.get("rotate").map(Val::as_bool).transpose()?.unwrap_or(true);
                shape.path = array_circular(&shape.path, center, n, angle, radial_step, mode, rotate);
            }
            "array_curve" => {
                let target = pos.first().ok_or_else(|| req("array_curve", "target"))?.as_path()?;
                let mode = if let Some(d) = kw.get("dist") {
                    ArrayCurveMode::Distance(d.as_num()?)
                } else {
                    let n = kw.get("n").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(8.0) as usize;
                    ArrayCurveMode::NumItems(n)
                };
                let rot = match kw.get("rot").map(Val::as_str).transpose()?.unwrap_or("freeform") {
                    "flat" => ArrayCurveRot::Flat,
                    "none" => ArrayCurveRot::None,
                    _ => ArrayCurveRot::Freeform,
                };
                shape.path = array_curve(&shape.path, target, mode, rot);
            }
            "move" => {
                let dx = pos.first().ok_or_else(|| req("move", "dx"))?.as_num()?;
                let dy = pos.get(1).ok_or_else(|| req("move", "dy"))?.as_num()?;
                shape.path = shape.path.transform(Affine2::translate(dx, dy));
            }
            "rot" => {
                let deg = pos.first().ok_or_else(|| req("rot", "deg"))?.as_num()?;
                let pivot = kw
                    .get("pivot")
                    .map(Val::as_vec2)
                    .transpose()?
                    .unwrap_or_else(|| shape.path.bbox().center());
                shape.path = shape.path.transform(Affine2::rotate_around(deg.to_radians(), pivot));
            }
            "scale" => {
                let sx = pos.first().ok_or_else(|| req("scale", "sx"))?.as_num()?;
                let sy = pos.get(1).map(Val::as_num).transpose()?.unwrap_or(sx);
                let pivot = kw
                    .get("pivot")
                    .map(Val::as_vec2)
                    .transpose()?
                    .unwrap_or_else(|| shape.path.bbox().center());
                shape.path = shape.path.transform(Affine2::scale_around(sx, sy, pivot));
            }
            "mirror" => {
                let xf = if pos.len() >= 2 {
                    Affine2::mirror_line(pos[0].as_vec2()?, pos[1].as_vec2()?)
                } else {
                    let c = shape.path.bbox().center();
                    match pos.first().map(Val::as_str).transpose()?.unwrap_or("x") {
                        "y" => Affine2::mirror_line(Vec2::new(c.x, c.y - 1.0), Vec2::new(c.x, c.y + 1.0)),
                        _ => Affine2::mirror_line(Vec2::new(c.x - 1.0, c.y), Vec2::new(c.x + 1.0, c.y)),
                    }
                };
                shape.path = shape.path.transform(xf);
            }
            "simplify" => {
                let tol = pos.first().map(Val::as_num).transpose()?.unwrap_or(0.3);
                shape.path = simplify(&shape.path, tol);
            }
            "smooth" => {
                let iters = pos.first().map(Val::as_num).transpose()?.unwrap_or(2.0) as usize;
                shape.path = smooth(&shape.path, iters);
            }
            "pucker_bloat" => {
                let amt = pos.first().ok_or_else(|| req("pucker_bloat", "amt"))?.as_num()?;
                shape.path = pucker_bloat(&shape.path, amt);
            }
            "zig_zag" => {
                let amp = pos.first().ok_or_else(|| req("zig_zag", "amp"))?.as_num()?;
                let ridges = kw.get("ridges").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(4.0) as usize;
                let sm = kw.get("smooth").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.path = zig_zag(&shape.path, amp, ridges, sm);
            }
            "roughen" => {
                let amp = pos.first().ok_or_else(|| req("roughen", "amp"))?.as_num()?;
                let detail = kw.get("detail").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(4.0) as usize;
                shape.path = roughen(&shape.path, amp, detail, self.doc.seed);
            }
            "hatch" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(45.0);
                let spacing = kw.get("spacing").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(4.0);
                let cross = kw.get("cross").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.path = hatch(&shape.path, angle, spacing, cross);
            }
            "warp" => {
                let style_str = kw.get("style").or_else(|| pos.first()).ok_or_else(|| req("warp", "style"))?.as_str()?;
                let style = WarpStyle::parse(style_str)
                    .ok_or_else(|| EvalError::Runtime(format!("unknown warp style '{style_str}'")))?;
                let bend = kw.get("bend").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(40.0);
                let axis = match kw.get("axis").map(Val::as_str).transpose()?.unwrap_or("horizontal") {
                    "vertical" | "v" => WarpAxis::Vertical,
                    _ => WarpAxis::Horizontal,
                };
                let h_distort = kw.get("h").map(Val::as_num).transpose()?.unwrap_or(0.0);
                let v_distort = kw.get("v").map(Val::as_num).transpose()?.unwrap_or(0.0);
                shape.path = warp_path(
                    &shape.path,
                    WarpOptions {
                        style,
                        axis,
                        bend,
                        h_distort,
                        v_distort,
                    },
                );
            }
            "stroke_profile" => {
                let raw = pos.first().ok_or_else(|| req("stroke_profile", "stops"))?;
                let Val::List(items) = raw else {
                    return Err(EvalError::Runtime("stroke_profile expects list of (t, wl, wr)".to_owned()));
                };
                let mut stops = Vec::with_capacity(items.len());
                for it in items {
                    let nums = it.as_nums()?;
                    if nums.len() >= 3 {
                        stops.push(WidthStop { t: nums[0], left: nums[1], right: nums[2] });
                    } else if nums.len() == 2 {
                        stops.push(WidthStop { t: nums[0], left: nums[1] * 0.5, right: nums[1] * 0.5 });
                    }
                }
                shape.path = variable_width_stroke(&shape.path, &stops);
            }
            "dash_corners" => {
                let d = kw.get("dash").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(6.0);
                let g = kw.get("gap").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(4.0);
                shape.path = corner_aligned_dash(&shape.path, d, g);
            }
            "brush_calligraphic" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(45.0);
                let roundness = kw.get("roundness").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(0.25);
                let size = kw.get("size").or_else(|| pos.get(2)).map(Val::as_num).transpose()?.unwrap_or(8.0);
                shape.path = brush_calligraphic(&shape.path, angle, roundness, size);
            }
            "brush_art" => {
                let target = pos.first().ok_or_else(|| req("brush_art", "target"))?.as_path()?;
                let (g0, g1) = if let Some(g) = kw.get("guides") {
                    let v = g.as_vec2()?;
                    (v.x, v.y)
                } else {
                    (0.0, 1.0)
                };
                let flip = kw.get("flip").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.path = brush_art(&shape.path, target, g0, g1, flip);
            }
            "brush_scatter" => {
                let target = pos.first().ok_or_else(|| req("brush_scatter", "target"))?.as_path()?;
                let n = kw.get("n").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(10.0) as usize;
                let sz = kw.get("size").map(Val::as_vec2).transpose()?.map_or((0.75, 1.25), |v| (v.x, v.y));
                let sc = kw.get("scatter").map(Val::as_vec2).transpose()?.map_or((-4.0, 4.0), |v| (v.x, v.y));
                let rot = kw.get("rot").map(Val::as_vec2).transpose()?.map_or((-15.0, 15.0), |v| (v.x, v.y));
                let align = kw.get("align").map(Val::as_bool).transpose()?.unwrap_or(true);
                shape.path = brush_scatter(&shape.path, target, n, sz, sc, rot, align, self.doc.seed);
            }
            "scribble" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(45.0);
                let spacing = kw.get("spacing").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(3.5);
                let curv = kw.get("curviness").map(Val::as_num).transpose()?.unwrap_or(0.4);
                let var = kw.get("variation").map(Val::as_num).transpose()?.unwrap_or(1.5);
                shape.path = scribble_fill(&shape.path, angle, spacing, curv, var, self.doc.seed);
            }
            "transform_each" => {
                let scale = kw.get("scale").map(Val::as_vec2).transpose()?.map_or((1.0, 1.0), |v| (v.x, v.y));
                let mv = kw.get("move").map(Val::as_vec2).transpose()?.unwrap_or(Vec2::ZERO);
                let rot = kw.get("rot").map(Val::as_num).transpose()?.unwrap_or(0.0);
                let rx = kw.get("reflect_x").map(Val::as_bool).transpose()?.unwrap_or(false);
                let ry = kw.get("reflect_y").map(Val::as_bool).transpose()?.unwrap_or(false);
                let rnd = kw.get("random").map(Val::as_bool).transpose()?.unwrap_or(false);
                let copies = kw.get("copies").map(Val::as_num).transpose()?.unwrap_or(1.0) as usize;
                shape.path = transform_each(&shape.path, scale, mv, rot, rx, ry, rnd, copies, self.doc.seed);
            }
            "tweak" => {
                let hx = kw.get("h").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(3.0);
                let hy = kw.get("v").or_else(|| pos.get(1)).map(Val::as_num).transpose()?.unwrap_or(hx);
                let anc = kw.get("anchors").map(Val::as_bool).transpose()?.unwrap_or(true);
                let ih = kw.get("in_handles").map(Val::as_bool).transpose()?.unwrap_or(true);
                let oh = kw.get("out_handles").map(Val::as_bool).transpose()?.unwrap_or(true);
                shape.path = tweak_path(&shape.path, hx, hy, anc, ih, oh, self.doc.seed);
            }
            "repeat_grid" => {
                let nx = pos.first().ok_or_else(|| req("repeat_grid", "nx"))?.as_num()? as usize;
                let ny = pos.get(1).ok_or_else(|| req("repeat_grid", "ny"))?.as_num()? as usize;
                let dx = pos.get(2).ok_or_else(|| req("repeat_grid", "dx"))?.as_num()?;
                let dy = pos.get(3).ok_or_else(|| req("repeat_grid", "dy"))?.as_num()?;
                let tile = TileType::parse(kw.get("tile").map(Val::as_str).transpose()?.unwrap_or("grid"));
                let off = kw.get("offset").map(Val::as_num).transpose()?.unwrap_or(0.5);
                let fr = FlipMode::parse(kw.get("flip_row").map(Val::as_str).transpose()?.unwrap_or("none"));
                let fc = FlipMode::parse(kw.get("flip_col").map(Val::as_str).transpose()?.unwrap_or("none"));
                shape.path = repeat_grid(&shape.path, nx, ny, dx, dy, tile, off, fr, fc);
            }
            "symmetry" => {
                let angle = kw.get("angle").or_else(|| pos.first()).map(Val::as_num).transpose()?.unwrap_or(90.0);
                let center = kw.get("center").map(Val::as_vec2).transpose()?.unwrap_or_else(|| shape.path.bbox().center());
                let clip_c = kw.get("clip").map(Val::as_bool).transpose()?.unwrap_or(true);
                shape.path = symmetry_repeat(&shape.path, center, angle, clip_c);
            }
            "align" => {
                let mode = pos.first().ok_or_else(|| req("align", "mode"))?.as_str()?;
                let target_bb = match kw.get("to") {
                    Some(Val::Shape(s)) => s.path.bbox(),
                    _ => self.doc.artboard.bounds_with_bleed(),
                };
                let bb = shape.path.bbox();
                if !bb.is_empty() && !target_bb.is_empty() {
                    let (dx, dy) = match mode.to_ascii_lowercase().as_str() {
                        "left" => (target_bb.min.x - bb.min.x, 0.0),
                        "right" => (target_bb.max.x - bb.max.x, 0.0),
                        "h_center" => (target_bb.center().x - bb.center().x, 0.0),
                        "top" => (0.0, target_bb.min.y - bb.min.y),
                        "bottom" => (0.0, target_bb.max.y - bb.max.y),
                        "v_center" => (0.0, target_bb.center().y - bb.center().y),
                        "center" => (target_bb.center().x - bb.center().x, target_bb.center().y - bb.center().y),
                        _ => (0.0, 0.0),
                    };
                    shape.path = shape.path.transform(Affine2::translate(dx, dy));
                }
            }
            "add_fill" => {
                let paint = pos.first().ok_or_else(|| req("add_fill", "paint"))?.as_paint_sw(&self.doc.swatches)?;
                shape.extra_fills.push(paint);
            }
            "add_stroke" => {
                let st = build_stroke_from_args(&pos, &kw, &self.doc.swatches)?;
                shape.extra_strokes.push(st);
            }
            "blend_mode" => {
                let m = pos.first().ok_or_else(|| req("blend_mode", "mode"))?.as_str()?;
                shape.blend_mode = BlendMode::parse(m)
                    .ok_or_else(|| EvalError::Runtime(format!("unknown blend mode '{m}'")))?;
            }
            "mask" => {
                let m = pos.first().ok_or_else(|| req("mask", "shape"))?.as_path()?;
                let invert = kw.get("invert").map(Val::as_bool).transpose()?.unwrap_or(false);
                shape.opacity_mask = Some((m.clone(), invert));
            }
            "fill" => {
                let paint = pos.first().ok_or_else(|| req("fill", "color"))?.as_paint_sw(&self.doc.swatches)?;
                shape.fill = paint;
                if let Some(r) = kw.get("rule") {
                    shape.fill_rule = match r.as_str()? {
                        "evenodd" | "even_odd" => FillRule::EvenOdd,
                        _ => FillRule::NonZero,
                    };
                }
            }
            "no_fill" => {
                shape.fill = Paint::None;
            }
            "stroke" => {
                shape.stroke = Some(build_stroke_from_args(&pos, &kw, &self.doc.swatches)?);
            }
            "no_stroke" => {
                shape.stroke = None;
            }
            "opacity" => {
                shape.opacity = pos.first().ok_or_else(|| req("opacity", "value"))?.as_num()?.clamp(0.0, 1.0);
            }
            "clip" => {
                let mask = pos.first().ok_or_else(|| req("clip", "mask"))?.as_path()?;
                shape.clip_path = Some(mask.clone());
            }
            "layer" => {
                pos.first()
                    .ok_or_else(|| req("layer", "name"))?
                    .as_str()?
                    .clone_into(&mut shape.layer);
            }
            "hide" => {
                shape.visible = false;
            }
            "show" => {
                shape.visible = true;
            }
            other => return Err(EvalError::Runtime(format!("unknown pipe operation '{other}'"))),
        }
        Ok(shape)
    }

    fn eval_args(&mut self, args: &[Arg]) -> Result<(Vec<Val>, BTreeMap<String, Val>), EvalError> {
        let mut pos = Vec::new();
        let mut kw = BTreeMap::new();
        for a in args {
            let v = self.eval_expr(&a.expr)?;
            if let Some(k) = &a.name {
                kw.insert(k.clone(), v);
            } else {
                pos.push(v);
            }
        }
        Ok((pos, kw))
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Val, EvalError> {
        match expr {
            Expr::Num(v) => Ok(Val::Num(*v)),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Str(s) => Ok(Val::Str(s.clone())),
            Expr::Ident(id) => match id.as_str() {
                "pi" | "PI" => Ok(Val::Num(PI)),
                "tau" | "TAU" => Ok(Val::Num(TAU)),
                // Unquoted semantic keywords (like Forma's `vertical`, `x`, `y`, `all`, `sharp`)
                "all" | "sharp" | "convex" | "concave" | "top" | "bottom" | "left" | "right"
                | "x" | "y" | "inscribed" | "circumscribed" | "round" | "bevel" | "butt"
                | "square" | "circular" | "const_dist" | "g1" | "g2" | "g3" | "none" => {
                    if let Some(v) = self.vars.get(id) {
                        Ok(v.clone())
                    } else {
                        Ok(Val::Str(id.clone()))
                    }
                }
                _ => self
                    .vars
                    .get(id)
                    .cloned()
                    .ok_or_else(|| EvalError::Runtime(format!("undefined identifier '{id}'"))),
            },
            Expr::Tuple(xs) => {
                let vals: Result<Vec<Val>, _> = xs.iter().map(|e| self.eval_expr(e)).collect();
                let vals = vals?;
                if vals.len() == 2 {
                    if let (Ok(x), Ok(y)) = (vals[0].as_num(), vals[1].as_num()) {
                        return Ok(Val::Vec2(Vec2::new(x, y)));
                    }
                }
                Ok(Val::List(vals))
            }
            Expr::List(xs) => {
                let vals: Result<Vec<Val>, _> = xs.iter().map(|e| self.eval_expr(e)).collect();
                Ok(Val::List(vals?))
            }
            Expr::UnaryNeg(inner) => Ok(Val::Num(-self.eval_expr(inner)?.as_num()?)),
            Expr::Binary { op, lhs, rhs } => {
                let a = self.eval_expr(lhs)?.as_num()?;
                let b = self.eval_expr(rhs)?.as_num()?;
                Ok(Val::Num(match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => a / b,
                }))
            }
            Expr::Call(c) => {
                let (pos, kw) = self.eval_args(&c.args)?;
                match c.name.as_str() {
                    "sqrt" => Ok(Val::Num(pos.first().ok_or_else(|| req("sqrt", "x"))?.as_num()?.sqrt())),
                    "sin" => Ok(Val::Num(pos.first().ok_or_else(|| req("sin", "x"))?.as_num()?.sin())),
                    "cos" => Ok(Val::Num(pos.first().ok_or_else(|| req("cos", "x"))?.as_num()?.cos())),
                    "tan" => Ok(Val::Num(pos.first().ok_or_else(|| req("tan", "x"))?.as_num()?.tan())),
                    "abs" => Ok(Val::Num(pos.first().ok_or_else(|| req("abs", "x"))?.as_num()?.abs())),
                    "deg" => Ok(Val::Num(pos.first().ok_or_else(|| req("deg", "x"))?.as_num()?.to_degrees())),
                    "rad" => Ok(Val::Num(pos.first().ok_or_else(|| req("rad", "x"))?.as_num()?.to_radians())),
                    "min" => Ok(Val::Num(
                        pos.first().ok_or_else(|| req("min", "a"))?.as_num()?.min(
                            pos.get(1).ok_or_else(|| req("min", "b"))?.as_num()?,
                        ),
                    )),
                    "max" => Ok(Val::Num(
                        pos.first().ok_or_else(|| req("max", "a"))?.as_num()?.max(
                            pos.get(1).ok_or_else(|| req("max", "b"))?.as_num()?,
                        ),
                    )),
                    "oklch" => {
                        let l = pos.first().ok_or_else(|| req("oklch", "l"))?.as_num()?;
                        let ch = pos.get(1).ok_or_else(|| req("oklch", "c"))?.as_num()?;
                        let h = pos.get(2).ok_or_else(|| req("oklch", "h"))?.as_num()?;
                        let a = pos.get(3).map(Val::as_num).transpose()?.unwrap_or(1.0);
                        Ok(Val::Paint(Paint::Solid(Color::from_oklch(l, ch, h, a))))
                    }
                    "cmyk" => {
                        let c = pos.first().ok_or_else(|| req("cmyk", "c"))?.as_num()?.clamp(0.0, 1.0);
                        let m = pos.get(1).ok_or_else(|| req("cmyk", "m"))?.as_num()?.clamp(0.0, 1.0);
                        let y = pos.get(2).ok_or_else(|| req("cmyk", "y"))?.as_num()?.clamp(0.0, 1.0);
                        let k = pos.get(3).ok_or_else(|| req("cmyk", "k"))?.as_num()?.clamp(0.0, 1.0);
                        let a = pos.get(4).map(Val::as_num).transpose()?.unwrap_or(1.0).clamp(0.0, 1.0);
                        let r = (1.0 - c) * (1.0 - k);
                        let g = (1.0 - m) * (1.0 - k);
                        let b = (1.0 - y) * (1.0 - k);
                        Ok(Val::Paint(Paint::Solid(Color::rgba(r, g, b, a))))
                    }
                    "linear" => {
                        let p0 = pos.first().ok_or_else(|| req("linear", "p0"))?.as_vec2()?;
                        let p1 = pos.get(1).ok_or_else(|| req("linear", "p1"))?.as_vec2()?;
                        let c0 = pos.get(2).ok_or_else(|| req("linear", "c0"))?.as_color_sw(&self.doc.swatches)?;
                        let c1 = pos.get(3).ok_or_else(|| req("linear", "c1"))?.as_color_sw(&self.doc.swatches)?;
                        let interp = match kw.get("interp").map(Val::as_str).transpose()?.unwrap_or("perceptual") {
                            "classic" | "srgb" => GradientInterp::Classic,
                            _ => GradientInterp::Perceptual,
                        };
                        let mid = kw.get("midpoint").map(Val::as_num).transpose()?.unwrap_or(0.5);
                        Ok(Val::Paint(Paint::LinearGradient {
                            p0,
                            p1,
                            stops: vec![
                                GradientStop { offset: 0.0, color: c0, midpoint: mid },
                                GradientStop::new(1.0, c1),
                            ],
                            interp,
                        }))
                    }
                    "radial" => {
                        let center = pos.first().ok_or_else(|| req("radial", "center"))?.as_vec2()?;
                        let radius = pos.get(1).ok_or_else(|| req("radial", "r"))?.as_num()?;
                        let c0 = pos.get(2).ok_or_else(|| req("radial", "c0"))?.as_color_sw(&self.doc.swatches)?;
                        let c1 = pos.get(3).ok_or_else(|| req("radial", "c1"))?.as_color_sw(&self.doc.swatches)?;
                        let focal = kw.get("focal").map(Val::as_vec2).transpose()?;
                        let interp = match kw.get("interp").map(Val::as_str).transpose()?.unwrap_or("perceptual") {
                            "classic" | "srgb" => GradientInterp::Classic,
                            _ => GradientInterp::Perceptual,
                        };
                        Ok(Val::Paint(Paint::RadialGradient {
                            center,
                            radius,
                            focal,
                            stops: vec![
                                GradientStop::new(0.0, c0),
                                GradientStop::new(1.0, c1),
                            ],
                            interp,
                        }))
                    }
                    "freeform" => {
                        let raw = pos.first().ok_or_else(|| req("freeform", "points"))?;
                        let Val::List(items) = raw else {
                            return Err(EvalError::Runtime("freeform expects list of (x, y, color[, spread])".to_owned()));
                        };
                        let mut points = Vec::with_capacity(items.len());
                        for it in items {
                            if let Val::List(parts) = it {
                                if parts.len() >= 3 {
                                    let x = parts[0].as_num()?;
                                    let y = parts[1].as_num()?;
                                    let color = parts[2].as_color_sw(&self.doc.swatches)?;
                                    let spread = parts.get(3).map(Val::as_num).transpose()?.unwrap_or(28.0);
                                    points.push(FreeformPoint { pos: Vec2::new(x, y), color, spread });
                                }
                            }
                        }
                        Ok(Val::Paint(Paint::FreeformGradient { points }))
                    }
                    _ => {
                        // Allow inline primitive expressions like `diff(circle(10, at=(50, 50)))`
                        let _ = kw;
                        let s = self.eval_source("_tmp", c)?;
                        Ok(Val::Shape(Box::new(s)))
                    }
                }
            }
        }
    }
}

fn extract_at_list(kw: &BTreeMap<String, Val>) -> Result<Vec<Vec2>, EvalError> {
    match kw.get("at") {
        None => Ok(vec![Vec2::ZERO]),
        Some(Val::Vec2(v)) => Ok(vec![*v]),
        Some(Val::List(xs)) => {
            if xs.len() == 2 && xs[0].as_num().is_ok() && xs[1].as_num().is_ok() {
                Ok(vec![Vec2::new(xs[0].as_num()?, xs[1].as_num()?)])
            } else {
                xs.iter().map(Val::as_vec2).collect()
            }
        }
        Some(other) => Err(EvalError::Runtime(format!("invalid at= value: {other:?}"))),
    }
}

fn parse_units(s: &str) -> Result<Units, EvalError> {
    match s.to_ascii_lowercase().as_str() {
        "px" => Ok(Units::Px),
        "mm" => Ok(Units::Mm),
        "pt" => Ok(Units::Pt),
        "in" => Ok(Units::In),
        other => Err(EvalError::Runtime(format!("unknown units '{other}'"))),
    }
}

fn parse_corner_sel(s: &str) -> CornerSelector {
    match s.to_ascii_lowercase().as_str() {
        "sharp" => CornerSelector::Sharp,
        "convex" => CornerSelector::Convex,
        "concave" => CornerSelector::Concave,
        "top" => CornerSelector::Top,
        "bottom" => CornerSelector::Bottom,
        "left" => CornerSelector::Left,
        "right" => CornerSelector::Right,
        _ => CornerSelector::All,
    }
}

fn parse_join(s: &str) -> JoinStyle {
    match s.to_ascii_lowercase().as_str() {
        "sharp" | "miter" => JoinStyle::Sharp,
        "bevel" => JoinStyle::Bevel,
        _ => JoinStyle::Round,
    }
}

fn parse_cap(s: &str) -> CapStyle {
    match s.to_ascii_lowercase().as_str() {
        "butt" => CapStyle::Butt,
        "square" => CapStyle::Square,
        _ => CapStyle::Round,
    }
}

fn build_stroke_from_args(
    pos: &[Val],
    kw: &BTreeMap<String, Val>,
    swatches: &BTreeMap<String, Color>,
) -> Result<StrokeStyle, EvalError> {
    let paint = pos
        .first()
        .ok_or_else(|| req("stroke", "color"))?
        .as_paint_sw(swatches)?;
    let width = kw
        .get("width")
        .or_else(|| kw.get("w"))
        .or_else(|| pos.get(1))
        .map(Val::as_num)
        .transpose()?
        .unwrap_or(1.0);
    let cap = parse_cap(kw.get("cap").map(Val::as_str).transpose()?.unwrap_or("round"));
    let join = parse_join(kw.get("join").map(Val::as_str).transpose()?.unwrap_or("round"));
    let dash = kw.get("dash").map(Val::as_nums).transpose()?.unwrap_or_default();
    let align = match kw.get("align").map(Val::as_str).transpose()?.unwrap_or("center") {
        "inside" => StrokeAlign::Inside,
        "outside" => StrokeAlign::Outside,
        _ => StrokeAlign::Center,
    };
    let arrow_start = kw
        .get("arrow_start")
        .map(Val::as_str)
        .transpose()?
        .map_or(ArrowStyle::None, ArrowStyle::parse);
    let arrow_end = kw
        .get("arrow_end")
        .or_else(|| kw.get("arrow"))
        .map(Val::as_str)
        .transpose()?
        .map_or(ArrowStyle::None, ArrowStyle::parse);
    let arrow_scale = kw
        .get("arrow_scale")
        .map(Val::as_num)
        .transpose()?
        .unwrap_or(1.0);
    Ok(StrokeStyle {
        paint,
        width,
        cap,
        join,
        miter_limit: 4.0,
        dash,
        align,
        arrow_start,
        arrow_end,
        arrow_scale,
    })
}

fn req(stage: &str, param: &str) -> EvalError {
    EvalError::Runtime(format!("{stage}() missing required parameter '{param}'"))
}
