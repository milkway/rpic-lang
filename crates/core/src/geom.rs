//! Geometry primitives. pic works in a Cartesian plane with y pointing up;
//! internal units are pic "inches" (scaled to device units by each backend).

use std::ops::{Add, Div, Mul, Sub};

/// A point / 2-vector in pic coordinate space (inches, y-up).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ZERO: Point = Point { x: 0.0, y: 0.0 };

    pub fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }

    /// Euclidean distance to another point.
    pub fn dist(self, other: Point) -> f64 {
        (self - other).len()
    }

    /// Length (magnitude) of this point treated as a vector.
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }

    /// Linear interpolation: `self` at t=0, `other` at t=1.
    pub fn lerp(self, other: Point, t: f64) -> Point {
        self + (other - self) * t
    }

    /// Rotate around the origin by `angle` radians (counter-clockwise).
    pub fn rotate(self, angle: f64) -> Point {
        let (s, c) = angle.sin_cos();
        Point::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f64> for Point {
    type Output = Point;
    fn mul(self, k: f64) -> Point {
        Point::new(self.x * k, self.y * k)
    }
}
impl Div<f64> for Point {
    type Output = Point;
    fn div(self, k: f64) -> Point {
        Point::new(self.x / k, self.y / k)
    }
}

/// An axis-aligned bounding box. Empty until the first point is added.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bbox {
    pub min: Point,
    pub max: Point,
    empty: bool,
}

impl Default for Bbox {
    fn default() -> Self {
        Bbox::new()
    }
}

impl Bbox {
    /// Add the cover of an axis-aligned rect after rotating it `deg` (CCW,
    /// model space) about `pivot`. The pivot must match where the renderer
    /// actually rotates the ink — for a label that is the text anchor, not the
    /// rect centre (a justified label's anchor is its left/right edge), so the
    /// four corners are rotated exactly rather than assuming a centred spin.
    pub(crate) fn add_rect_rotated_about(
        &mut self,
        min: Point,
        max: Point,
        pivot: Point,
        deg: f64,
    ) {
        let (sin, cos) = deg.to_radians().sin_cos();
        for (cx, cy) in [
            (min.x, min.y),
            (max.x, min.y),
            (min.x, max.y),
            (max.x, max.y),
        ] {
            let (dx, dy) = (cx - pivot.x, cy - pivot.y);
            self.add(Point::new(
                pivot.x + dx * cos - dy * sin,
                pivot.y + dx * sin + dy * cos,
            ));
        }
    }

    pub fn new() -> Self {
        Bbox {
            min: Point::ZERO,
            max: Point::ZERO,
            empty: true,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// Extend the box to include a point.
    pub fn add(&mut self, p: Point) {
        if !p.x.is_finite() || !p.y.is_finite() {
            return;
        }
        if self.empty {
            self.min = p;
            self.max = p;
            self.empty = false;
        } else {
            self.min.x = self.min.x.min(p.x);
            self.min.y = self.min.y.min(p.y);
            self.max.x = self.max.x.max(p.x);
            self.max.y = self.max.y.max(p.y);
        }
    }

    /// Merge another bounding box into this one.
    pub fn union(&mut self, other: &Bbox) {
        if !other.empty {
            self.add(other.min);
            self.add(other.max);
        }
    }

    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }
}

/// The box of the arc of radius `r` about `c` from angle `a0` to `a1`
/// (either sense): its two ends and every point where it crosses an axis
/// direction — the exact extent, as dpic has it.
pub fn arc_bbox(c: Point, r: f64, a0: f64, a1: f64) -> Bbox {
    let at = |t: f64| c + Point::new(t.cos(), t.sin()) * r;
    let mut bb = Bbox::new();
    bb.add(at(a0));
    bb.add(at(a1));
    if !(a0.is_finite() && a1.is_finite()) {
        return bb;
    }
    let (lo, hi) = if a0 <= a1 { (a0, a1) } else { (a1, a0) };
    let quarter = std::f64::consts::FRAC_PI_2;
    if hi - lo >= 4.0 * quarter {
        bb.add(c - Point::new(r, r));
        bb.add(c + Point::new(r, r));
        return bb;
    }
    // less than a full turn: at most four crossings (and no endless count
    // where the angles are too large for `+ 1` to move them)
    let first = (lo / quarter).ceil();
    for n in 0..4 {
        let a = (first + f64::from(n)) * quarter;
        if a > hi {
            break;
        }
        bb.add(at(a));
    }
    bb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_box_is_exact_and_ends() {
        let q = std::f64::consts::FRAC_PI_2;
        let bb = arc_bbox(Point::ZERO, 1.0, 0.2, q + 0.2);
        assert!((bb.max.y - 1.0).abs() < 1e-12, "{bb:?}");
        let cw = arc_bbox(Point::ZERO, 1.0, q + 0.2, 0.2);
        assert!((cw.max.y - 1.0).abs() < 1e-12, "{cw:?}");
        assert!((arc_bbox(Point::ZERO, 1.0, 0.0, 7.0).width() - 2.0).abs() < 1e-12);
        // angles too large for `+ 1` to move the count
        let far = arc_bbox(Point::ZERO, 1.0, 1e20, 1e20);
        assert!(far.width() <= 2.0);
    }

    #[test]
    fn point_ops() {
        let a = Point::new(1.0, 2.0);
        let b = Point::new(3.0, 4.0);
        assert_eq!(a + b, Point::new(4.0, 6.0));
        assert_eq!(b - a, Point::new(2.0, 2.0));
        assert_eq!(a * 2.0, Point::new(2.0, 4.0));
        assert_eq!(a.lerp(b, 0.5), Point::new(2.0, 3.0));
        assert!((Point::new(3.0, 4.0).len() - 5.0).abs() < 1e-12);
    }

    #[test]
    fn bbox_grows() {
        let mut bb = Bbox::new();
        assert!(bb.is_empty());
        bb.add(Point::new(1.0, 1.0));
        bb.add(Point::new(-1.0, 3.0));
        assert_eq!(bb.min, Point::new(-1.0, 1.0));
        assert_eq!(bb.max, Point::new(1.0, 3.0));
        assert_eq!(bb.width(), 2.0);
        assert_eq!(bb.height(), 2.0);
    }
}
