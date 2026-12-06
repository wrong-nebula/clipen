//! Deterministic 2D geometric & production linter (0-token-when-clean).

use clipen_geom::{BBox, Path2D, Vec2};

/// Deterministic topological & geometric audit summary for a [`Path2D`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PathAudit {
    pub self_intersections: usize,
    pub open_count: usize,
    pub closed_count: usize,
    pub sliver_count: usize,
    pub winding_consistent: bool,
    pub out_of_bounds: bool,
    pub bbox: BBox,
    pub area: f64,
    pub perimeter: f64,
}

/// Audit a path against artboard `bounds` (if provided).
pub fn audit_path(path: &Path2D, bounds: Option<BBox>) -> PathAudit {
    let mut self_intersections = 0usize;
    let mut sliver_count = 0usize;

    for sp in &path.subpaths {
        let pts = sp.flatten(0.1);
        self_intersections += count_polyline_self_intersections(&pts, sp.closed);
        if sp.closed && sp.signed_area().abs() < 1e-4 {
            sliver_count += 1;
        }
    }

    let bbox = path.bbox();
    let out_of_bounds = bounds.is_some_and(|b| {
        !bbox.is_empty()
            && (bbox.min.x < b.min.x - 1e-4
                || bbox.min.y < b.min.y - 1e-4
                || bbox.max.x > b.max.x + 1e-4
                || bbox.max.y > b.max.y + 1e-4)
    });

    PathAudit {
        self_intersections,
        open_count: path.open_count(),
        closed_count: path.closed_count(),
        sliver_count,
        winding_consistent: self_intersections == 0,
        out_of_bounds,
        bbox,
        area: path.area(),
        perimeter: path.perimeter(),
    }
}

fn count_polyline_self_intersections(pts: &[Vec2], closed: bool) -> usize {
    let n = pts.len();
    let segs = if closed { n } else { n.saturating_sub(1) };
    if segs < 4 {
        return 0;
    }
    let mut count = 0usize;
    for i in 0..segs {
        let a0 = pts[i];
        let a1 = pts[(i + 1) % n];
        for j in (i + 2)..segs {
            if closed && i == 0 && j == segs - 1 {
                continue;
            }
            let b0 = pts[j];
            let b1 = pts[(j + 1) % n];
            let da = a1 - a0;
            let db = b1 - b0;
            let denom = da.cross(db);
            if denom.abs() < 1e-12 {
                continue;
            }
            let ab = b0 - a0;
            let t = ab.cross(db) / denom;
            let u = ab.cross(da) / denom;
            if t > 1e-5 && t < 1.0 - 1e-5 && u > 1e-5 && u < 1.0 - 1e-5 {
                count += 1;
            }
        }
    }
    count
}
