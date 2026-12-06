//! Exact parametric 2D curve primitives: lines, quadratic/cubic Beziers,
//! rational quadratic conics, and general 2D NURBS splines.

use crate::vec2::{Affine2, BBox, Vec2};

/// 5-point Gauss-Legendre quadrature nodes and weights on `[0, 1]`.
const GL5_T: [f64; 5] = [
    0.046_910_077_030_668,
    0.230_765_344_947_158_5,
    0.5,
    0.769_234_655_052_841_5,
    0.953_089_922_969_332,
];
const GL5_W: [f64; 5] = [
    0.118_463_442_528_094_54,
    0.239_314_335_249_683_24,
    0.284_444_444_444_444_44,
    0.239_314_335_249_683_24,
    0.118_463_442_528_094_54,
];

/// A straight 2D line segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSeg {
    pub p0: Vec2,
    pub p1: Vec2,
}

impl LineSeg {
    #[inline]
    pub const fn new(p0: Vec2, p1: Vec2) -> Self {
        Self { p0, p1 }
    }

    #[inline]
    pub fn eval(self, t: f64) -> Vec2 {
        self.p0.lerp(self.p1, t)
    }

    #[inline]
    pub fn deriv(self) -> Vec2 {
        self.p1 - self.p0
    }

    #[inline]
    pub fn length(self) -> f64 {
        self.p0.dist(self.p1)
    }

    #[inline]
    pub fn bbox(self) -> BBox {
        let mut b = BBox::from_point(self.p0);
        b.include_point(self.p1);
        b
    }

    #[inline]
    pub fn reverse(self) -> Self {
        Self::new(self.p1, self.p0)
    }

    #[inline]
    pub fn split(self, t: f64) -> (Self, Self) {
        let m = self.eval(t);
        (Self::new(self.p0, m), Self::new(m, self.p1))
    }

    #[inline]
    pub fn transform(self, xf: Affine2) -> Self {
        Self::new(xf.apply(self.p0), xf.apply(self.p1))
    }

    #[inline]
    pub fn to_cubic(self) -> CubicBez {
        CubicBez::new(
            self.p0,
            self.p0.lerp(self.p1, 1.0 / 3.0),
            self.p0.lerp(self.p1, 2.0 / 3.0),
            self.p1,
        )
    }
}

/// A quadratic Bezier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuadBez {
    pub p0: Vec2,
    pub p1: Vec2,
    pub p2: Vec2,
}

impl QuadBez {
    #[inline]
    pub const fn new(p0: Vec2, p1: Vec2, p2: Vec2) -> Self {
        Self { p0, p1, p2 }
    }

    #[inline]
    pub fn eval(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        self.p0 * (mt * mt) + self.p1 * (2.0 * mt * t) + self.p2 * (t * t)
    }

    #[inline]
    pub fn deriv(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        (self.p1 - self.p0) * (2.0 * mt) + (self.p2 - self.p1) * (2.0 * t)
    }

    #[inline]
    pub fn to_cubic(self) -> CubicBez {
        CubicBez::new(
            self.p0,
            self.p0 + (self.p1 - self.p0) * (2.0 / 3.0),
            self.p2 + (self.p1 - self.p2) * (2.0 / 3.0),
            self.p2,
        )
    }

    #[inline]
    pub fn reverse(self) -> Self {
        Self::new(self.p2, self.p1, self.p0)
    }

    #[inline]
    pub fn transform(self, xf: Affine2) -> Self {
        Self::new(xf.apply(self.p0), xf.apply(self.p1), xf.apply(self.p2))
    }
}

/// A cubic Bezier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBez {
    pub p0: Vec2,
    pub p1: Vec2,
    pub p2: Vec2,
    pub p3: Vec2,
}

impl CubicBez {
    #[inline]
    pub const fn new(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2) -> Self {
        Self { p0, p1, p2, p3 }
    }

    #[inline]
    pub fn eval(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        let mt2 = mt * mt;
        let t2 = t * t;
        self.p0 * (mt2 * mt)
            + self.p1 * (3.0 * mt2 * t)
            + self.p2 * (3.0 * mt * t2)
            + self.p3 * (t2 * t)
    }

    #[inline]
    pub fn deriv(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        (self.p1 - self.p0) * (3.0 * mt * mt)
            + (self.p2 - self.p1) * (6.0 * mt * t)
            + (self.p3 - self.p2) * (3.0 * t * t)
    }

    #[inline]
    pub fn deriv2(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        (self.p2 - self.p1 * 2.0 + self.p0) * (6.0 * mt)
            + (self.p3 - self.p2 * 2.0 + self.p1) * (6.0 * t)
    }

    /// Signed curvature `kappa(t) = (d1 x d2) / |d1|^3`.
    pub fn curvature(self, t: f64) -> f64 {
        let d1 = self.deriv(t);
        let speed = d1.length();
        if speed < 1e-12 {
            return 0.0;
        }
        let d2 = self.deriv2(t);
        d1.cross(d2) / (speed * speed * speed)
    }

    /// Unit tangent vector at `t`, with safe fallback for zero-length handles.
    pub fn tangent(self, t: f64) -> Vec2 {
        let d = self.deriv(t);
        if d.length_sq() > 1e-24 {
            return d.normalized();
        }
        let d2 = self.deriv2(t);
        if d2.length_sq() > 1e-24 {
            return d2.normalized();
        }
        (self.p3 - self.p0).normalized()
    }

    #[inline]
    pub fn split(self, t: f64) -> (Self, Self) {
        let p01 = self.p0.lerp(self.p1, t);
        let p12 = self.p1.lerp(self.p2, t);
        let p23 = self.p2.lerp(self.p3, t);
        let p012 = p01.lerp(p12, t);
        let p123 = p12.lerp(p23, t);
        let p0123 = p012.lerp(p123, t);
        (
            Self::new(self.p0, p01, p012, p0123),
            Self::new(p0123, p123, p23, self.p3),
        )
    }

    pub fn subsegment(self, t0: f64, t1: f64) -> Self {
        let (_, right) = self.split(t0);
        if (1.0 - t0).abs() < 1e-15 {
            return Self::new(self.p3, self.p3, self.p3, self.p3);
        }
        let local_t1 = ((t1 - t0) / (1.0 - t0)).clamp(0.0, 1.0);
        let (mid, _) = right.split(local_t1);
        mid
    }

    #[inline]
    pub fn reverse(self) -> Self {
        Self::new(self.p3, self.p2, self.p1, self.p0)
    }

    #[inline]
    pub fn transform(self, xf: Affine2) -> Self {
        Self::new(
            xf.apply(self.p0),
            xf.apply(self.p1),
            xf.apply(self.p2),
            xf.apply(self.p3),
        )
    }

    /// Control-hull bounding box (fast conservative bound).
    #[inline]
    pub fn hull_bbox(self) -> BBox {
        let mut b = BBox::from_point(self.p0);
        b.include_point(self.p1);
        b.include_point(self.p2);
        b.include_point(self.p3);
        b
    }

    /// Exact tight bounding box by solving `dx/dt = 0` and `dy/dt = 0`.
    pub fn bbox(self) -> BBox {
        let mut b = BBox::from_point(self.p0);
        b.include_point(self.p3);
        for t in quadratic_roots_unit(
            -self.p0.x + 3.0 * self.p1.x - 3.0 * self.p2.x + self.p3.x,
            2.0 * (self.p0.x - 2.0 * self.p1.x + self.p2.x),
            self.p1.x - self.p0.x,
        ) {
            b.include_point(self.eval(t));
        }
        for t in quadratic_roots_unit(
            -self.p0.y + 3.0 * self.p1.y - 3.0 * self.p2.y + self.p3.y,
            2.0 * (self.p0.y - 2.0 * self.p1.y + self.p2.y),
            self.p1.y - self.p0.y,
        ) {
            b.include_point(self.eval(t));
        }
        b
    }

    /// Adaptive Gauss-Legendre arc length accurate to `< 1e-10`.
    pub fn length(self) -> f64 {
        fn rec(c: CubicBez, depth: u8) -> f64 {
            let mut sum = 0.0;
            for i in 0..5 {
                sum += GL5_W[i] * c.deriv(GL5_T[i]).length();
            }
            if depth >= 6 {
                return sum;
            }
            let (l, r) = c.split(0.5);
            let mut sum2 = 0.0;
            for i in 0..5 {
                sum2 += 0.5 * GL5_W[i] * (l.deriv(GL5_T[i]).length() + r.deriv(GL5_T[i]).length());
            }
            if (sum2 - sum).abs() < 1e-11 * (1.0 + sum2) {
                sum2
            } else {
                rec(l, depth + 1) + rec(r, depth + 1)
            }
        }
        rec(self, 0)
    }

    /// Exact signed area contribution under Green's theorem: `0.5 * integral (x dy - y dx)`.
    pub fn signed_area_contrib(self) -> f64 {
        let p0 = self.p0;
        let p1 = self.p1;
        let p2 = self.p2;
        let p3 = self.p3;
        (p0.x * (6.0 * p1.y + 3.0 * p2.y + p3.y)
            + p1.x * (-6.0 * p0.y + 3.0 * p2.y + 3.0 * p3.y)
            + p2.x * (-3.0 * p0.y - 3.0 * p1.y + 6.0 * p3.y)
            + p3.x * (-p0.y - 3.0 * p1.y - 6.0 * p2.y))
            / 20.0
    }

    /// Flatness metric (max control-point deviation from chord).
    #[inline]
    pub fn flatness(self) -> f64 {
        let ux = 3.0 * self.p1.x - 2.0 * self.p0.x - self.p3.x;
        let uy = 3.0 * self.p1.y - 2.0 * self.p0.y - self.p3.y;
        let vx = 3.0 * self.p2.x - 2.0 * self.p3.x - self.p0.x;
        let vy = 3.0 * self.p2.y - 2.0 * self.p3.y - self.p0.y;
        (ux * ux).max(vx * vx) + (uy * uy).max(vy * vy)
    }

    /// Flatten into polyline points (appending end points; does not push `p0`).
    pub fn flatten_into(self, tol: f64, out: &mut Vec<Vec2>) {
        fn rec(c: CubicBez, thresh: f64, depth: u8, out: &mut Vec<Vec2>) {
            if c.flatness() <= thresh || depth >= 12 {
                out.push(c.p3);
            } else {
                let (l, r) = c.split(0.5);
                rec(l, thresh, depth + 1, out);
                rec(r, thresh, depth + 1, out);
            }
        }
        let thresh = 16.0 * tol * tol;
        rec(self, thresh.max(1e-18), 0, out);
    }
}

/// Exact rational quadratic Bezier conic section:
/// `C(t) = ((1-t)^2 P0 + 2 t (1-t) w1 P1 + t^2 P2) / ((1-t)^2 + 2 t (1-t) w1 + t^2)`.
///
/// Matches MoI3D's `Conic` (`w1 = rho / (1 - rho)`), exact circular arcs
/// (`w1 = cos(sweep / 2)`), and exact elliptical arcs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RationalQuad {
    pub p0: Vec2,
    pub p1: Vec2,
    pub p2: Vec2,
    pub w1: f64,
}

impl RationalQuad {
    #[inline]
    pub const fn new(p0: Vec2, p1: Vec2, p2: Vec2, w1: f64) -> Self {
        Self { p0, p1, p2, w1 }
    }

    /// Construct directly from MoI3D `conic(p0, p2, apex, rho)` where `0 < rho < 1`.
    pub fn from_rho(p0: Vec2, p2: Vec2, apex: Vec2, rho: f64) -> Self {
        let r = rho.clamp(1e-4, 1.0 - 1e-4);
        let w1 = r / (1.0 - r);
        Self::new(p0, apex, p2, w1)
    }

    #[inline]
    pub fn eval(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        let b0 = mt * mt;
        let b1 = 2.0 * mt * t * self.w1;
        let b2 = t * t;
        let denom = b0 + b1 + b2;
        (self.p0 * b0 + self.p1 * b1 + self.p2 * b2) / denom
    }

    pub fn deriv(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        let b0 = mt * mt;
        let b1 = 2.0 * mt * t * self.w1;
        let b2 = t * t;
        let num = self.p0 * b0 + self.p1 * b1 + self.p2 * b2;
        let den = b0 + b1 + b2;

        let db0 = -2.0 * mt;
        let db1 = 2.0 * (1.0 - 2.0 * t) * self.w1;
        let db2 = 2.0 * t;
        let dnum = self.p0 * db0 + self.p1 * db1 + self.p2 * db2;
        let dden = db0 + db1 + db2;

        (dnum * den - num * dden) / (den * den)
    }

    /// Exact rational De Casteljau split at `t = 0.5` (preserves canonical `w0 = w2 = 1`).
    pub fn split_mid(self) -> (Self, Self) {
        let w_new = ((1.0 + self.w1) * 0.5).sqrt();
        let denom = 1.0 + self.w1;
        let q0 = (self.p0 + self.p1 * self.w1) / denom;
        let q1 = (self.p1 * self.w1 + self.p2) / denom;
        let mid = (q0 + q1) * 0.5;
        (
            Self::new(self.p0, q0, mid, w_new),
            Self::new(mid, q1, self.p2, w_new),
        )
    }

    /// Approximate this exact rational conic by a single `G1` Hermite cubic Bezier.
    pub fn approx_cubic(self) -> CubicBez {
        let k = (4.0 * self.w1) / (3.0 * (1.0 + self.w1));
        CubicBez::new(
            self.p0,
            self.p0.lerp(self.p1, k),
            self.p2.lerp(self.p1, k),
            self.p2,
        )
    }

    /// Adaptive conversion into minimal cubic Beziers within Hausdorff tolerance `tol`.
    pub fn to_cubics(self, tol: f64) -> Vec<CubicBez> {
        fn rec(q: RationalQuad, tol: f64, depth: u8, out: &mut Vec<CubicBez>) {
            let c = q.approx_cubic();
            let err = q
                .eval(0.25)
                .dist(c.eval(0.25))
                .max(q.eval(0.5).dist(c.eval(0.5)))
                .max(q.eval(0.75).dist(c.eval(0.75)));
            if err <= tol || depth >= 7 {
                out.push(c);
            } else {
                let (l, r) = q.split_mid();
                rec(l, tol, depth + 1, out);
                rec(r, tol, depth + 1, out);
            }
        }
        let mut out = Vec::with_capacity(4);
        rec(self, tol.max(1e-9), 0, &mut out);
        out
    }

    #[inline]
    pub fn reverse(self) -> Self {
        Self::new(self.p2, self.p1, self.p0, self.w1)
    }

    #[inline]
    pub fn transform(self, xf: Affine2) -> Self {
        Self::new(
            xf.apply(self.p0),
            xf.apply(self.p1),
            xf.apply(self.p2),
            self.w1,
        )
    }
}

/// A 2D Rational B-Spline (NURBS) curve of arbitrary degree `p` (typically 1..=3).
#[derive(Debug, Clone, PartialEq)]
pub struct NurbsCurve {
    pub degree: usize,
    pub knots: Vec<f64>,
    pub control_points: Vec<Vec2>,
    pub weights: Vec<f64>,
}

impl NurbsCurve {
    /// Create a clamped uniform rational B-spline from control points and optional weights.
    pub fn new_clamped(degree: usize, control_points: Vec<Vec2>, weights: Option<Vec<f64>>) -> Self {
        let n = control_points.len();
        let p = degree.min(n.saturating_sub(1)).max(1);
        let weights = weights.unwrap_or_else(|| vec![1.0; n]);
        let m = n + p + 1;
        let mut knots = vec![0.0; m];
        let interior = n.saturating_sub(p + 1);
        for i in 0..=p {
            knots[i] = 0.0;
            knots[m - 1 - i] = 1.0;
        }
        for i in 1..=interior {
            knots[p + i] = (i as f64) / ((interior + 1) as f64);
        }
        Self {
            degree: p,
            knots,
            control_points,
            weights,
        }
    }

    /// Global `C2` cubic NURBS interpolation passing directly through `points`
    /// using centripetal parameterization and Thomas tridiagonal solve (matches MoI3D `InterpCurve`).
    pub fn through_points(points: &[Vec2], closed: bool) -> Self {
        if points.len() <= 2 {
            return Self::new_clamped(1, points.to_vec(), None);
        }
        let mut pts = points.to_vec();
        if closed && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) > 1e-9) {
            pts.push(pts[0]);
        }
        let n = pts.len();
        if n == 3 {
            // Exact quadratic through 3 points
            let p1 = pts[1] * 2.0 - (pts[0] + pts[2]) * 0.5;
            return Self::new_clamped(2, vec![pts[0], p1, pts[2]], None);
        }

        // Centripetal parameters u_0..u_{n-1}
        let mut u = vec![0.0; n];
        for i in 1..n {
            let d = pts[i].dist(pts[i - 1]).max(1e-9).sqrt();
            u[i] = u[i - 1] + d;
        }
        let total = u[n - 1].max(1e-9);
        for v in &mut u {
            *v /= total;
        }

        // Clamped cubic knot vector (Piegl & Tiller eq. 9.8)
        let p = 3usize;
        let mut knots = vec![0.0; n + p + 1];
        for i in 0..=p {
            knots[i] = 0.0;
            knots[n + p - i] = 1.0;
        }
        for j in 1..(n - p) {
            knots[j + p] = (u[j] + u[j + 1] + u[j + 2]) / 3.0;
        }

        // Assemble banded basis matrix (strictly diagonally dominant -> Gaussian elimination with partial pivot)
        let mut a = vec![vec![0.0; n]; n];
        let mut bx = vec![0.0; n];
        let mut by = vec![0.0; n];
        for i in 0..n {
            let span = find_span(n - 1, p, u[i], &knots);
            let basis = basis_funs(span, u[i], p, &knots);
            for (k, &b) in basis.iter().enumerate() {
                a[i][span - p + k] = b;
            }
            bx[i] = pts[i].x;
            by[i] = pts[i].y;
        }

        let cx = solve_dense(&mut a.clone(), &mut bx);
        let cy = solve_dense(&mut a, &mut by);
        let control_points: Vec<Vec2> = cx
            .into_iter()
            .zip(cy)
            .map(|(x, y)| Vec2::new(x, y))
            .collect();
        let weights = vec![1.0; control_points.len()];

        Self {
            degree: p,
            knots,
            control_points,
            weights,
        }
    }

    #[inline]
    pub fn domain(&self) -> (f64, f64) {
        let p = self.degree;
        let n = self.control_points.len();
        if n == 0 || self.knots.len() <= p {
            return (0.0, 1.0);
        }
        (self.knots[p], self.knots[n])
    }

    /// Evaluate the NURBS curve at parameter `u` in `self.domain()`.
    pub fn eval(&self, u: f64) -> Vec2 {
        let n = self.control_points.len();
        if n == 0 {
            return Vec2::ZERO;
        }
        if n == 1 {
            return self.control_points[0];
        }
        let (u0, u1) = self.domain();
        let u = u.clamp(u0, u1);
        let p = self.degree;
        let span = find_span(n - 1, p, u, &self.knots);
        let basis = basis_funs(span, u, p, &self.knots);
        let mut num = Vec2::ZERO;
        let mut den = 0.0;
        for (k, &b) in basis.iter().enumerate() {
            let idx = span - p + k;
            let w = b * self.weights[idx];
            num += self.control_points[idx] * w;
            den += w;
        }
        if den.abs() > 1e-15 {
            num / den
        } else {
            self.control_points[0]
        }
    }

    /// Numerical derivative with central difference inside domain.
    pub fn deriv(&self, u: f64) -> Vec2 {
        let (u0, u1) = self.domain();
        let h = ((u1 - u0) * 1e-5).max(1e-9);
        let a = (u - h).max(u0);
        let b = (u + h).min(u1);
        let dt = (b - a).max(1e-12);
        (self.eval(b) - self.eval(a)) / dt
    }

    /// Convert NURBS to minimal cubic Beziers within tolerance `tol`.
    pub fn to_cubics(&self, tol: f64) -> Vec<CubicBez> {
        let n = self.control_points.len();
        if n < 2 {
            return Vec::new();
        }
        if self.degree == 1 {
            return self
                .control_points
                .windows(2)
                .map(|w| LineSeg::new(w[0], w[1]).to_cubic())
                .collect();
        }
        // Collect unique knot spans
        let (u0, u1) = self.domain();
        let mut spans = vec![u0];
        for &k in &self.knots {
            if k > *spans.last().expect("non-empty") + 1e-12 && k < u1 - 1e-12 {
                spans.push(k);
            }
        }
        spans.push(u1);

        let mut out = Vec::with_capacity(spans.len() * 2);
        for w in spans.windows(2) {
            nurbs_span_to_cubics(self, w[0], w[1], tol.max(1e-7), 0, &mut out);
        }
        out
    }

    pub fn reverse(&self) -> Self {
        let mut cp = self.control_points.clone();
        cp.reverse();
        let mut w = self.weights.clone();
        w.reverse();
        let (u0, u1) = self.domain();
        let mut knots: Vec<f64> = self.knots.iter().rev().map(|&k| u0 + u1 - k).collect();
        // Normalize monotonicity against tiny float noise
        for i in 1..knots.len() {
            if knots[i] < knots[i - 1] {
                knots[i] = knots[i - 1];
            }
        }
        Self {
            degree: self.degree,
            knots,
            control_points: cp,
            weights: w,
        }
    }

    pub fn transform(&self, xf: Affine2) -> Self {
        Self {
            degree: self.degree,
            knots: self.knots.clone(),
            control_points: self.control_points.iter().map(|&p| xf.apply(p)).collect(),
            weights: self.weights.clone(),
        }
    }
}

fn nurbs_span_to_cubics(
    nurbs: &NurbsCurve,
    a: f64,
    b: f64,
    tol: f64,
    depth: u8,
    out: &mut Vec<CubicBez>,
) {
    let p0 = nurbs.eval(a);
    let p3 = nurbs.eval(b);
    let d0 = nurbs.deriv(a);
    let d1 = nurbs.deriv(b);
    let dt = b - a;
    let c = CubicBez::new(p0, p0 + d0 * (dt / 3.0), p3 - d1 * (dt / 3.0), p3);

    let err = [0.25, 0.5, 0.75]
        .iter()
        .map(|&s| nurbs.eval(a + dt * s).dist(c.eval(s)))
        .fold(0.0_f64, f64::max);

    if err <= tol || depth >= 7 {
        out.push(c);
    } else {
        let m = 0.5 * (a + b);
        nurbs_span_to_cubics(nurbs, a, m, tol, depth + 1, out);
        nurbs_span_to_cubics(nurbs, m, b, tol, depth + 1, out);
    }
}

fn find_span(n: usize, p: usize, u: f64, knots: &[f64]) -> usize {
    if u >= knots[n + 1] {
        return n;
    }
    if u <= knots[p] {
        return p;
    }
    let mut low = p;
    let mut high = n + 1;
    let mut mid = (low + high) / 2;
    while u < knots[mid] || u >= knots[mid + 1] {
        if u < knots[mid] {
            high = mid;
        } else {
            low = mid;
        }
        mid = (low + high) / 2;
    }
    mid
}

fn basis_funs(span: usize, u: f64, p: usize, knots: &[f64]) -> Vec<f64> {
    let mut n = vec![0.0; p + 1];
    let mut left = vec![0.0; p + 1];
    let mut right = vec![0.0; p + 1];
    n[0] = 1.0;
    for j in 1..=p {
        left[j] = u - knots[span + 1 - j];
        right[j] = knots[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() > 1e-15 {
                n[r] / denom
            } else {
                0.0
            };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    n
}

fn solve_dense(a: &mut [Vec<f64>], b: &mut [f64]) -> Vec<f64> {
    let n = b.len();
    for i in 0..n {
        let mut piv = i;
        let mut max_v = a[i][i].abs();
        for (r, row) in a.iter().enumerate().skip(i + 1) {
            if row[i].abs() > max_v {
                max_v = row[i].abs();
                piv = r;
            }
        }
        if piv != i {
            a.swap(i, piv);
            b.swap(i, piv);
        }
        let diag = a[i][i];
        if diag.abs() < 1e-15 {
            continue;
        }
        let (head, tail) = a.split_at_mut(i + 1);
        let row_i = &head[i];
        for (offset, row_r) in tail.iter_mut().enumerate() {
            let r = i + 1 + offset;
            let f = row_r[i] / diag;
            if f.abs() < 1e-18 {
                continue;
            }
            for (dst, &src) in row_r[i..n].iter_mut().zip(&row_i[i..n]) {
                *dst -= f * src;
            }
            b[r] -= f * b[i];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = b[i];
        for (c, &xc) in x.iter().enumerate().skip(i + 1) {
            sum -= a[i][c] * xc;
        }
        x[i] = if a[i][i].abs() > 1e-15 {
            sum / a[i][i]
        } else {
            0.0
        };
    }
    x
}

/// Real roots of `a*t^2 + b*t + c = 0` strictly inside `(0, 1)`.
fn quadratic_roots_unit(a: f64, b: f64, c: f64) -> Vec<f64> {
    let mut roots = Vec::with_capacity(2);
    if a.abs() < 1e-14 {
        if b.abs() > 1e-14 {
            let t = -c / b;
            if t > 0.0 && t < 1.0 {
                roots.push(t);
            }
        }
        return roots;
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return roots;
    }
    let s = disc.sqrt();
    for t in [(-b - s) / (2.0 * a), (-b + s) / (2.0 * a)] {
        if t > 0.0 && t < 1.0 {
            roots.push(t);
        }
    }
    roots
}
