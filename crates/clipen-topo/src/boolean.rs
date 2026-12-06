//! Exact 2D planar boolean engine (`Union`, `Diff`, `Intersect`, `Xor`, and MoI3D `Merge`)
//! via planar edge arrangement, half-edge face tracing, and winding classification.

use std::collections::{BTreeMap, BTreeSet};

use clipen_geom::{Path2D, Subpath, Vec2};

/// Supported 2D planar boolean & Illustrator 10-mode Pathfinder operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    Union,
    Diff,
    /// Illustrator `Minus Back`: subtracts the base (`a`) from the front (`b`).
    MinusBack,
    Intersect,
    Xor,
    /// MoI3D `BooleanMerge` / Illustrator `Divide`: keeps all minimal atomic regions.
    Merge,
    /// Illustrator `Crop`: clips `a` to the boundary of `b` and preserves divided sub-regions.
    Crop,
    /// Illustrator `Outline`: splits all overlapping boundaries into open stroked edge segments.
    OutlineEdges,
}

/// Evaluate a 2D planar boolean between closed shapes `a` and `b`.
pub fn boolean_op(a: &Path2D, b: &Path2D, op: BooleanOp) -> Path2D {
    let polys_a: Vec<Vec<Vec2>> = a
        .subpaths
        .iter()
        .filter(|s| s.closed)
        .map(|s| s.flatten(0.04))
        .filter(|p| p.len() >= 3)
        .collect();
    let polys_b: Vec<Vec<Vec2>> = b
        .subpaths
        .iter()
        .filter(|s| s.closed)
        .map(|s| s.flatten(0.04))
        .filter(|p| p.len() >= 3)
        .collect();

    if polys_a.is_empty() {
        return match op {
            BooleanOp::Union | BooleanOp::Xor | BooleanOp::Merge | BooleanOp::MinusBack => b.clone(),
            BooleanOp::Diff | BooleanOp::Intersect | BooleanOp::Crop => Path2D::default(),
            BooleanOp::OutlineEdges => crate::edit::separate_path(b),
        };
    }
    if polys_b.is_empty() {
        return match op {
            BooleanOp::Union | BooleanOp::Diff | BooleanOp::Xor | BooleanOp::Merge => a.clone(),
            BooleanOp::MinusBack | BooleanOp::Intersect | BooleanOp::Crop => Path2D::default(),
            BooleanOp::OutlineEdges => crate::edit::separate_path(a),
        };
    }

    // Collect all edges from A and B
    let mut raw_edges: Vec<(Vec2, Vec2)> = Vec::new();
    for p in polys_a.iter().chain(polys_b.iter()) {
        for i in 0..p.len() {
            let u = p[i];
            let v = p[(i + 1) % p.len()];
            if u.dist_sq(v) > 1e-14 {
                raw_edges.push((u, v));
            }
        }
    }

    // Split every edge at all mutual intersections (planar arrangement)
    let split_edges = split_all_edges(&raw_edges);
    if op == BooleanOp::OutlineEdges {
        let mut sps = Vec::with_capacity(split_edges.len());
        for (u, v) in split_edges {
            sps.push(Subpath::from_polyline(&[u, v], false));
        }
        return Path2D::new(sps);
    }
    let mut faces: Vec<Vec<Vec2>> = extract_minimal_faces(&split_edges)
        .into_iter()
        .filter(|f| signed_poly_area(f).abs() >= 1e-5)
        .collect();

    // Sort faces largest-area first so any containing face precedes its strictly-nested holes
    faces.sort_by(|x, y| signed_poly_area(y).abs().total_cmp(&signed_poly_area(x).abs()));

    // Build immediate-parent containment map for disconnected nested loops (holes/islands)
    let nf = faces.len();
    let mut parent: Vec<Option<usize>> = vec![None; nf];
    for child in 0..nf {
        // Test whether `child` lies strictly inside an earlier (larger) face `cand`
        let test_pt = interior_sample_point(&faces[child], &[]);
        for cand in (0..child).rev() {
            if !shares_any_vertex(&faces[child], &faces[cand])
                && point_in_poly_even_odd(test_pt, &faces[cand])
            {
                parent[child] = Some(cand);
                break;
            }
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for (child, p) in parent.iter().enumerate() {
        if let Some(par) = *p {
            children[par].push(child);
        }
    }

    // Classify every minimal face using a sample point outside all its direct child holes
    let mut keep_face = vec![false; nf];
    for i in 0..nf {
        let hole_slices: Vec<&[Vec2]> = children[i].iter().map(|&c| faces[c].as_slice()).collect();
        let sample = interior_sample_point(&faces[i], &hole_slices);
        let in_a = point_in_multipoly(sample, &polys_a);
        let in_b = point_in_multipoly(sample, &polys_b);
        keep_face[i] = match op {
            BooleanOp::Union | BooleanOp::Merge => in_a || in_b,
            BooleanOp::Diff => in_a && !in_b,
            BooleanOp::MinusBack => !in_a && in_b,
            BooleanOp::Intersect | BooleanOp::Crop => in_a && in_b,
            BooleanOp::Xor => in_a ^ in_b,
            BooleanOp::OutlineEdges => false,
        };
    }

    if matches!(op, BooleanOp::Merge | BooleanOp::Crop) {
        let mut out_sps = Vec::new();
        for i in 0..nf {
            if keep_face[i] {
                out_sps.push(Subpath::from_polyline(&faces[i], true));
            }
        }
        return Path2D::new(out_sps);
    }

    // Group kept faces by connected component (top-level vs nested islands), dissolve shared
    // edges among adjacent kept faces, and emit reversed hole loops for unkept direct children.
    let mut kept_outers: Vec<Vec<Vec2>> = Vec::new();
    let mut holes: Vec<Vec<Vec2>> = Vec::new();
    for i in 0..nf {
        if keep_face[i] {
            // Skip redundant nested face if its immediate parent is also kept (absorbed into solid)
            if parent[i].is_some_and(|p| keep_face[p]) {
                continue;
            }
            kept_outers.push(faces[i].clone());
            // Any direct child that is NOT kept becomes an inner hole loop (CW winding)
            for &ch in &children[i] {
                if !keep_face[ch] {
                    let mut hole = faces[ch].clone();
                    if signed_poly_area(&hole) > 0.0 {
                        hole.reverse();
                    }
                    holes.push(hole);
                }
            }
        }
    }

    let mut merged = dissolve_adjacent_faces(&kept_outers);
    merged.extend(holes);
    Path2D::new(
        merged
            .into_iter()
            .map(|ring| Subpath::from_polyline(&ring, true))
            .collect(),
    )
}

fn shares_any_vertex(a: &[Vec2], b: &[Vec2]) -> bool {
    for &pa in a {
        let ka = quant_key(pa);
        for &pb in b {
            if ka == quant_key(pb) {
                return true;
            }
        }
    }
    false
}

const QUANT: f64 = 1e6;

fn quant_key(p: Vec2) -> (i64, i64) {
    ((p.x * QUANT).round() as i64, (p.y * QUANT).round() as i64)
}

fn split_all_edges(edges: &[(Vec2, Vec2)]) -> Vec<(Vec2, Vec2)> {
    let n = edges.len();
    let mut params: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; n];
    // Precompute bboxes for fast rejection
    let boxes: Vec<(f64, f64, f64, f64)> = edges
        .iter()
        .map(|&(a, b)| (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)))
        .collect();

    for i in 0..n {
        let (ax0, ay0, ax1, ay1) = boxes[i];
        let (a0, a1) = edges[i];
        for j in (i + 1)..n {
            let (bx0, by0, bx1, by1) = boxes[j];
            if ax1 + 1e-7 < bx0 || bx1 + 1e-7 < ax0 || ay1 + 1e-7 < by0 || by1 + 1e-7 < ay0 {
                continue;
            }
            let (b0, b1) = edges[j];
            let da = a1 - a0;
            let db = b1 - b0;
            let denom = da.cross(db);
            if denom.abs() > 1e-12 {
                let ab = b0 - a0;
                let t = ab.cross(db) / denom;
                let u = ab.cross(da) / denom;
                if (-1e-7..=1.0 + 1e-7).contains(&t) && (-1e-7..=1.0 + 1e-7).contains(&u) {
                    params[i].push(t.clamp(0.0, 1.0));
                    params[j].push(u.clamp(0.0, 1.0));
                }
            } else {
                // Collinear overlap check: project endpoints onto each other
                let len_a2 = da.length_sq();
                let len_b2 = db.length_sq();
                if len_a2 > 1e-14 && (b0 - a0).cross(da).abs() < 1e-6 * len_a2.sqrt() {
                    for &p in &[b0, b1] {
                        let t = (p - a0).dot(da) / len_a2;
                        if t > 1e-7 && t < 1.0 - 1e-7 {
                            params[i].push(t);
                        }
                    }
                    for &p in &[a0, a1] {
                        let u = (p - b0).dot(db) / len_b2;
                        if u > 1e-7 && u < 1.0 - 1e-7 {
                            params[j].push(u);
                        }
                    }
                }
            }
        }
    }

    let mut out = Vec::with_capacity(n * 2);
    for (i, &(a, b)) in edges.iter().enumerate() {
        let ts = &mut params[i];
        ts.sort_by(f64::total_cmp);
        let mut last_t = ts[0];
        for &t in ts.iter().skip(1) {
            if t - last_t > 1e-7 {
                let p0 = a.lerp(b, last_t);
                let p1 = a.lerp(b, t);
                if quant_key(p0) != quant_key(p1) {
                    out.push((p0, p1));
                }
                last_t = t;
            }
        }
    }
    out
}

/// Trace all minimal bounded faces of an undirected planar graph using sorted outgoing half-edges.
fn extract_minimal_faces(edges: &[(Vec2, Vec2)]) -> Vec<Vec<Vec2>> {
    struct HalfEdge {
        origin: usize,
        target: usize,
        angle: f64,
    }
    let mut vert_map: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut verts: Vec<Vec2> = Vec::new();
    let mut get_vid = |p: Vec2| -> usize {
        let key = quant_key(p);
        if let Some(&id) = vert_map.get(&key) {
            id
        } else {
            let id = verts.len();
            verts.push(p);
            vert_map.insert(key, id);
            id
        }
    };

    // Deduplicate undirected edges
    let mut unique_undir: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(a, b) in edges {
        let u = get_vid(a);
        let v = get_vid(b);
        if u != v {
            let key = if u < v { (u, v) } else { (v, u) };
            unique_undir.insert(key);
        }
    }

    // Build directed half-edges: he = 2*e (u->v), twin = 2*e+1 (v->u)
    let mut hes: Vec<HalfEdge> = Vec::with_capacity(unique_undir.len() * 2);
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for (u, v) in unique_undir {
        let duv = verts[v] - verts[u];
        let he_uv = hes.len();
        hes.push(HalfEdge {
            origin: u,
            target: v,
            angle: duv.angle(),
        });
        let he_vu = hes.len();
        hes.push(HalfEdge {
            origin: v,
            target: u,
            angle: (-duv).angle(),
        });
        outgoing[u].push(he_uv);
        outgoing[v].push(he_vu);
    }

    // Sort outgoing half-edges CCW around every vertex
    for adj in &mut outgoing {
        adj.sort_by(|&a, &b| hes[a].angle.total_cmp(&hes[b].angle));
    }

    // Next half-edge around a CCW bounded face: at target `v`, find twin `v->u` in `outgoing[v]`
    // and step to the previous entry clockwise (smallest left turn!)
    let mut next_he = vec![0usize; hes.len()];
    for (idx, he) in hes.iter().enumerate() {
        let twin = idx ^ 1;
        let adj = &outgoing[he.target];
        if let Some(pos) = adj.iter().position(|&h| h == twin) {
            let next_pos = if pos == 0 { adj.len() - 1 } else { pos - 1 };
            next_he[idx] = adj[next_pos];
        }
    }

    let mut visited = vec![false; hes.len()];
    let mut faces = Vec::new();
    for start in 0..hes.len() {
        if visited[start] {
            continue;
        }
        let mut ring = Vec::new();
        let mut curr = start;
        let mut guard = 0usize;
        while !visited[curr] && guard <= hes.len() {
            visited[curr] = true;
            ring.push(verts[hes[curr].origin]);
            curr = next_he[curr];
            guard += 1;
        }
        if curr == start && ring.len() >= 3 {
            // Bounded CCW faces have positive signed area; the unbounded exterior face has negative area
            if signed_poly_area(&ring) > 1e-6 {
                faces.push(ring);
            }
        }
    }
    faces
}

/// Cancel opposite directed edges shared by adjacent kept CCW faces and stitch remaining boundary cycles.
fn dissolve_adjacent_faces(faces: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    let mut vert_map: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut verts: Vec<Vec2> = Vec::new();
    let mut get_vid = |p: Vec2| -> usize {
        let key = quant_key(p);
        if let Some(&id) = vert_map.get(&key) {
            id
        } else {
            let id = verts.len();
            verts.push(p);
            vert_map.insert(key, id);
            id
        }
    };

    let mut dir_edges: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    for face in faces {
        let n = face.len();
        for i in 0..n {
            let u = get_vid(face[i]);
            let v = get_vid(face[(i + 1) % n]);
            if u == v {
                continue;
            }
            if let Some(cnt) = dir_edges.get_mut(&(v, u)) {
                if *cnt > 0 {
                    *cnt -= 1;
                    continue;
                }
            }
            *dir_edges.entry((u, v)).or_insert(0) += 1;
        }
    }

    // Build adjacency list of remaining boundary directed edges
    let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for ((u, v), cnt) in dir_edges {
        for _ in 0..cnt {
            adj.entry(u).or_default().push(v);
        }
    }

    // Stitch boundary loops cleanly (choosing rightmost turn at pinch vertices to keep simple loops)
    let mut loops = Vec::new();
    loop {
        let Some((&start_u, _)) = adj.iter().find(|(_, vs)| !vs.is_empty()) else {
            break;
        };
        let mut ring = Vec::new();
        let mut curr = start_u;
        let mut prev_dir = Vec2::X;
        let mut guard = 0usize;
        while guard < 100_000 {
            guard += 1;
            ring.push(verts[curr]);
            let Some(nexts) = adj.get_mut(&curr) else {
                break;
            };
            if nexts.is_empty() {
                break;
            }
            let pick_idx = if nexts.len() == 1 {
                0
            } else {
                // Pick next edge with smallest turn angle
                let base_a = (-prev_dir).angle();
                let mut best_i = 0;
                let mut best_a = f64::INFINITY;
                for (k, &cand) in nexts.iter().enumerate() {
                    let a = ((verts[cand] - verts[curr]).angle() - base_a)
                        .rem_euclid(std::f64::consts::TAU);
                    if a < best_a {
                        best_a = a;
                        best_i = k;
                    }
                }
                best_i
            };
            let next_v = nexts.remove(pick_idx);
            prev_dir = (verts[next_v] - verts[curr]).normalized();
            curr = next_v;
            if curr == start_u {
                break;
            }
        }
        if ring.len() >= 3 {
            loops.push(simplify_collinear(&ring));
        }
    }
    loops
}

fn simplify_collinear(pts: &[Vec2]) -> Vec<Vec2> {
    let n = pts.len();
    if n <= 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let d1 = (curr - prev).normalized();
        let d2 = (next - curr).normalized();
        if d1.cross(d2).abs() > 1e-6 || d1.dot(d2) < 0.0 {
            out.push(curr);
        }
    }
    if out.len() >= 3 {
        out
    } else {
        pts.to_vec()
    }
}

pub fn signed_poly_area(pts: &[Vec2]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        sum += pts[i].cross(pts[(i + 1) % n]);
    }
    0.5 * sum
}

/// Find a point guaranteed to lie strictly inside `poly` and outside all `holes`.
fn interior_sample_point(poly: &[Vec2], holes: &[&[Vec2]]) -> Vec2 {
    let n = poly.len();
    let valid = |p: Vec2| -> bool {
        point_in_poly_even_odd(p, poly) && !holes.iter().any(|h| point_in_poly_even_odd(p, h))
    };

    // Try centroid first (fast path for unpunctured convex faces)
    let mut c = Vec2::ZERO;
    for &p in poly {
        c += p;
    }
    c = c / (n as f64);
    if valid(c) {
        return c;
    }
    // Try nudging inward from edges (reliably avoids centered holes!)
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let d = b - a;
        let len = d.length();
        if len < 1e-9 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let inward = (d / len).perp();
        for &eps in &[1e-3, 1e-2, 1e-4, 5e-2] {
            let cand = mid + inward * (len * eps);
            if valid(cand) {
                return cand;
            }
        }
    }
    // Fallback: ear triangle centroid
    for i in 0..n {
        let a = poly[(i + n - 1) % n];
        let b = poly[i];
        let d = poly[(i + 1) % n];
        let tri_c = (a + b + d) / 3.0;
        if (b - a).cross(d - b) > 1e-9 && valid(tri_c) {
            return tri_c;
        }
    }
    c
}

fn point_in_multipoly(p: Vec2, polys: &[Vec<Vec2>]) -> bool {
    let mut inside = false;
    for poly in polys {
        if point_in_poly_even_odd(p, poly) {
            inside = !inside;
        }
    }
    inside
}

pub fn point_in_poly_even_odd(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let cond = (a.y > p.y) != (b.y > p.y);
        if cond {
            let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipen_geom::{circle, rect};

    #[test]
    fn boolean_inclusion_exclusion_area_exact() {
        let a = rect(Vec2::new(0.0, 0.0), 10.0, 10.0, 0.0);
        let b = rect(Vec2::new(5.0, 5.0), 10.0, 10.0, 0.0);
        let u = boolean_op(&a, &b, BooleanOp::Union);
        let i = boolean_op(&a, &b, BooleanOp::Intersect);
        let d = boolean_op(&a, &b, BooleanOp::Diff);
        let x = boolean_op(&a, &b, BooleanOp::Xor);
        let m = boolean_op(&a, &b, BooleanOp::Merge);

        assert!((u.area() - 175.0).abs() < 1e-2, "union={}", u.area());
        assert!((i.area() - 25.0).abs() < 1e-2, "isect={}", i.area());
        assert!((d.area() - 75.0).abs() < 1e-2, "diff={}", d.area());
        assert!((x.area() - 150.0).abs() < 1e-2, "xor={}", x.area());
        assert_eq!(m.subpaths.len(), 3, "merge should produce 3 atomic regions");
    }

    #[test]
    fn boolean_merge_two_circles_produces_3_regions_like_moi3d() {
        let a = circle(Vec2::new(46.0, 0.0), 5.5);
        let b = circle(Vec2::new(52.0, 0.0), 5.5);
        let merged = boolean_op(&a, &b, BooleanOp::Merge);
        assert_eq!(merged.subpaths.len(), 3);
        let total: f64 = merged.subpaths.iter().map(|s| s.signed_area().abs()).sum();
        let union = boolean_op(&a, &b, BooleanOp::Union);
        assert!((total - union.area()).abs() < 0.2);
    }

    #[test]
    fn boolean_diff_circle_hole_in_rect() {
        let a = rect(Vec2::new(0.0, 0.0), 20.0, 20.0, 0.0);
        let b = circle(Vec2::new(10.0, 10.0), 4.0);
        let diff = boolean_op(&a, &b, BooleanOp::Diff);
        assert_eq!(diff.subpaths.len(), 2);
        let expected = 400.0 - std::f64::consts::PI * 16.0;
        assert!((diff.area() - expected).abs() < 0.5, "got={} exp={expected}", diff.area());
    }
}
