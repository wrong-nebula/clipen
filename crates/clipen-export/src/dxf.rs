//! Pure-Rust CAD DXF R2000 (`AC1015`) exporter with exact `CIRCLE`, `ARC`, `LINE`,
//! `SPLINE` (degree 3 cubic Bezier), and `LWPOLYLINE` modes (matching MoI3D DXF options).

use std::fmt::Write as _;

use clipen_geom::{path::DEFAULT_CUBIC_TOL, Affine2, PrimitiveHint, Segment};
use clipen_scene::Document;

/// DXF curve representation mode (matching MoI3D `DXFDialog.htm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DxfCurveMode {
    #[default]
    Splines,
    Polylines,
}

/// DXF export options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DxfOptions {
    pub mode: DxfCurveMode,
    pub polyline_tol: f64,
}

impl Default for DxfOptions {
    fn default() -> Self {
        Self {
            mode: DxfCurveMode::Splines,
            polyline_tol: 0.05,
        }
    }
}

/// Export a [`Document`] into CAD-ready DXF R2000 text (Y-up CAD orientation).
pub fn export_dxf(doc: &Document, opts: DxfOptions) -> String {
    let ab = &doc.artboard;
    // Always output standard CAD Y-up coordinates
    let to_svg = ab.to_svg_transform();
    let svg_to_cad = Affine2::translate(0.0, ab.height).then(Affine2::scale(1.0, -1.0));
    let xf = svg_to_cad.then(to_svg);

    let mut out = String::with_capacity(4096);
    out.push_str(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );

    for shape in &doc.shapes {
        if !shape.visible || shape.path.is_empty() {
            continue;
        }
        let cad_path = shape.path.transform(xf);
        let layer = if shape.layer.is_empty() {
            "0"
        } else {
            &shape.layer
        };

        for sp in &cad_path.subpaths {
            match sp.hint {
                PrimitiveHint::Circle { center, radius } => {
                    let _ = write!(
                        out,
                        "0\nCIRCLE\n8\n{layer}\n10\n{:.6}\n20\n{:.6}\n30\n0.0\n40\n{:.6}\n",
                        center.x, center.y, radius
                    );
                    continue;
                }
                PrimitiveHint::Arc {
                    center,
                    radius,
                    start_rad,
                    sweep_rad,
                } => {
                    let (a0, a1) = if sweep_rad >= 0.0 {
                        (start_rad.to_degrees(), (start_rad + sweep_rad).to_degrees())
                    } else {
                        ((start_rad + sweep_rad).to_degrees(), start_rad.to_degrees())
                    };
                    let _ = write!(
                        out,
                        "0\nARC\n8\n{layer}\n10\n{:.6}\n20\n{:.6}\n30\n0.0\n40\n{:.6}\n50\n{:.6}\n51\n{:.6}\n",
                        center.x,
                        center.y,
                        radius,
                        a0.rem_euclid(360.0),
                        a1.rem_euclid(360.0)
                    );
                    continue;
                }
                _ => {}
            }

            match opts.mode {
                DxfCurveMode::Polylines => {
                    let pts = sp.flatten(opts.polyline_tol);
                    if pts.len() >= 2 {
                        let flag = i32::from(sp.closed);
                        let _ = write!(
                            out,
                            "0\nLWPOLYLINE\n8\n{layer}\n90\n{}\n70\n{flag}\n",
                            pts.len()
                        );
                        for p in pts {
                            let _ = write!(out, "10\n{:.6}\n20\n{:.6}\n", p.x, p.y);
                        }
                    }
                }
                DxfCurveMode::Splines => {
                    for seg in &sp.segments {
                        match seg {
                            Segment::Line(l) => {
                                let _ = write!(
                                    out,
                                    "0\nLINE\n8\n{layer}\n10\n{:.6}\n20\n{:.6}\n30\n0.0\n11\n{:.6}\n21\n{:.6}\n31\n0.0\n",
                                    l.p0.x, l.p0.y, l.p1.x, l.p1.y
                                );
                            }
                            _ => {
                                for c in seg.to_cubics(DEFAULT_CUBIC_TOL) {
                                    // Exact degree-3 clamped cubic Bezier DXF SPLINE
                                    let _ = write!(
                                        out,
                                        "0\nSPLINE\n8\n{layer}\n70\n8\n71\n3\n72\n8\n73\n4\n74\n0\n\
                                         40\n0.0\n40\n0.0\n40\n0.0\n40\n0.0\n40\n1.0\n40\n1.0\n40\n1.0\n40\n1.0\n\
                                         10\n{:.6}\n20\n{:.6}\n30\n0.0\n\
                                         10\n{:.6}\n20\n{:.6}\n30\n0.0\n\
                                         10\n{:.6}\n20\n{:.6}\n30\n0.0\n\
                                         10\n{:.6}\n20\n{:.6}\n30\n0.0\n",
                                        c.p0.x, c.p0.y, c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    out.push_str("0\nENDSEC\n0\nEOF\n");
    out
}
