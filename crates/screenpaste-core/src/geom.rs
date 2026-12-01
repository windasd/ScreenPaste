//! 2-D geometry in device-independent or physical pixels, y pointing down.
//!
//! These mirror the WPF value types the C# app was written against (`Point`, `Vector`,
//! `Size`, `Rect`, `Matrix`) closely enough that ported logic and its tests keep their
//! meaning: `Rect` has WPF's empty rectangle, its inclusive `contains`, and its
//! `intersect` / `union` rules; `Matrix` multiplies row vectors, so `a * b` is "first `a`,
//! then `b`".

use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

/// A position.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ORIGIN: Point = Point { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// The point as a vector from the origin.
    pub const fn to_vector(self) -> Vector {
        Vector {
            x: self.x,
            y: self.y,
        }
    }

    /// Straight-line distance to `other`.
    pub fn distance_to(self, other: Point) -> f64 {
        (other - self).length()
    }
}

/// A displacement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vector {
    pub x: f64,
    pub y: f64,
}

impl Vector {
    pub const ZERO: Vector = Vector { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y
    }

    /// The same direction at length 1; NaN components for the zero vector, as in WPF.
    pub fn normalized(self) -> Vector {
        self / self.length()
    }

    pub fn dot(self, other: Vector) -> f64 {
        self.x * other.x + self.y * other.y
    }

    /// The z component of the 3-D cross product (positive when `other` turns clockwise
    /// from `self` on a y-down screen).
    pub fn cross(self, other: Vector) -> f64 {
        self.x * other.y - self.y * other.x
    }

    pub const fn to_point(self) -> Point {
        Point {
            x: self.x,
            y: self.y,
        }
    }
}

impl Add<Vector> for Point {
    type Output = Point;
    fn add(self, v: Vector) -> Point {
        Point::new(self.x + v.x, self.y + v.y)
    }
}

impl AddAssign<Vector> for Point {
    fn add_assign(&mut self, v: Vector) {
        self.x += v.x;
        self.y += v.y;
    }
}

impl Sub<Vector> for Point {
    type Output = Point;
    fn sub(self, v: Vector) -> Point {
        Point::new(self.x - v.x, self.y - v.y)
    }
}

impl SubAssign<Vector> for Point {
    fn sub_assign(&mut self, v: Vector) {
        self.x -= v.x;
        self.y -= v.y;
    }
}

impl Sub for Point {
    type Output = Vector;
    fn sub(self, other: Point) -> Vector {
        Vector::new(self.x - other.x, self.y - other.y)
    }
}

impl Add for Vector {
    type Output = Vector;
    fn add(self, v: Vector) -> Vector {
        Vector::new(self.x + v.x, self.y + v.y)
    }
}

impl AddAssign for Vector {
    fn add_assign(&mut self, v: Vector) {
        self.x += v.x;
        self.y += v.y;
    }
}

impl Sub for Vector {
    type Output = Vector;
    fn sub(self, v: Vector) -> Vector {
        Vector::new(self.x - v.x, self.y - v.y)
    }
}

impl SubAssign for Vector {
    fn sub_assign(&mut self, v: Vector) {
        self.x -= v.x;
        self.y -= v.y;
    }
}

impl Neg for Vector {
    type Output = Vector;
    fn neg(self) -> Vector {
        Vector::new(-self.x, -self.y)
    }
}

impl Mul<f64> for Vector {
    type Output = Vector;
    fn mul(self, k: f64) -> Vector {
        Vector::new(self.x * k, self.y * k)
    }
}

impl Mul<Vector> for f64 {
    type Output = Vector;
    fn mul(self, v: Vector) -> Vector {
        v * self
    }
}

impl MulAssign<f64> for Vector {
    fn mul_assign(&mut self, k: f64) {
        self.x *= k;
        self.y *= k;
    }
}

impl Div<f64> for Vector {
    type Output = Vector;
    fn div(self, k: f64) -> Vector {
        Vector::new(self.x / k, self.y / k)
    }
}

/// A width and height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    /// WPF's `Size.Empty`: negative infinity on both sides.
    pub const EMPTY: Size = Size {
        width: f64::NEG_INFINITY,
        height: f64::NEG_INFINITY,
    };

    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    pub fn is_empty(self) -> bool {
        self.width < 0.0
    }
}

/// An axis-aligned rectangle with WPF `Rect` semantics.
///
/// Unlike WPF the constructor does not throw on a negative side; callers that build one
/// from two corners use [`Rect::from_points`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for Rect {
    /// `default(Rect)` in C# is the zero rectangle at the origin, not `Rect.Empty`.
    fn default() -> Self {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    }
}

impl Rect {
    /// WPF's `Rect.Empty`: positioned at +infinity with negative-infinite sides.
    pub const EMPTY: Rect = Rect {
        x: f64::INFINITY,
        y: f64::INFINITY,
        width: f64::NEG_INFINITY,
        height: f64::NEG_INFINITY,
    };

    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The smallest rectangle holding both corners (WPF `new Rect(p1, p2)`).
    pub fn from_points(a: Point, b: Point) -> Self {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        Self::new(x, y, (b.x - a.x).abs(), (b.y - a.y).abs())
    }

    pub fn from_origin_size(origin: Point, size: Size) -> Self {
        Self::new(origin.x, origin.y, size.width, size.height)
    }

    pub fn is_empty(&self) -> bool {
        self.width < 0.0
    }

    pub fn left(&self) -> f64 {
        self.x
    }

    pub fn top(&self) -> f64 {
        self.y
    }

    pub fn right(&self) -> f64 {
        if self.is_empty() {
            f64::NEG_INFINITY
        } else {
            self.x + self.width
        }
    }

    pub fn bottom(&self) -> f64 {
        if self.is_empty() {
            f64::NEG_INFINITY
        } else {
            self.y + self.height
        }
    }

    pub fn top_left(&self) -> Point {
        Point::new(self.left(), self.top())
    }

    pub fn top_right(&self) -> Point {
        Point::new(self.right(), self.top())
    }

    pub fn bottom_left(&self) -> Point {
        Point::new(self.left(), self.bottom())
    }

    pub fn bottom_right(&self) -> Point {
        Point::new(self.right(), self.bottom())
    }

    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn size(&self) -> Size {
        if self.is_empty() {
            Size::EMPTY
        } else {
            Size::new(self.width, self.height)
        }
    }

    /// Edges inclusive, as in WPF.
    pub fn contains(&self, p: Point) -> bool {
        !self.is_empty()
            && p.x >= self.x
            && p.x - self.width <= self.x
            && p.y >= self.y
            && p.y - self.height <= self.y
    }

    pub fn contains_rect(&self, r: &Rect) -> bool {
        !self.is_empty()
            && !r.is_empty()
            && self.x <= r.x
            && self.y <= r.y
            && self.x + self.width >= r.x + r.width
            && self.y + self.height >= r.y + r.height
    }

    /// True when the two share any point, edges included.
    pub fn intersects_with(&self, r: &Rect) -> bool {
        !self.is_empty()
            && !r.is_empty()
            && r.left() <= self.right()
            && r.right() >= self.left()
            && r.top() <= self.bottom()
            && r.bottom() >= self.top()
    }

    /// The overlap, or [`Rect::EMPTY`] when there is none.
    pub fn intersect(&self, r: &Rect) -> Rect {
        if !self.intersects_with(r) {
            return Rect::EMPTY;
        }
        let left = self.left().max(r.left());
        let top = self.top().max(r.top());
        let width = (self.right().min(r.right()) - left).max(0.0);
        let height = (self.bottom().min(r.bottom()) - top).max(0.0);
        Rect::new(left, top, width, height)
    }

    /// The smallest rectangle holding both.
    pub fn union(&self, r: &Rect) -> Rect {
        if self.is_empty() {
            return *r;
        }
        if r.is_empty() {
            return *self;
        }
        let left = self.left().min(r.left());
        let top = self.top().min(r.top());
        let width = if r.width == f64::INFINITY || self.width == f64::INFINITY {
            f64::INFINITY
        } else {
            (self.right().max(r.right()) - left).max(0.0)
        };
        let height = if r.height == f64::INFINITY || self.height == f64::INFINITY {
            f64::INFINITY
        } else {
            (self.bottom().max(r.bottom()) - top).max(0.0)
        };
        Rect::new(left, top, width, height)
    }

    pub fn union_point(&self, p: Point) -> Rect {
        self.union(&Rect::from_points(p, p))
    }

    /// Moved by `(dx, dy)`; the empty rectangle stays empty.
    pub fn offset(&self, dx: f64, dy: f64) -> Rect {
        if self.is_empty() {
            return *self;
        }
        Rect::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    pub fn offset_by(&self, v: Vector) -> Rect {
        self.offset(v.x, v.y)
    }

    /// Grown by `dx` on the left and right and `dy` on the top and bottom; empty when that
    /// leaves a negative side.
    pub fn inflate(&self, dx: f64, dy: f64) -> Rect {
        if self.is_empty() {
            return *self;
        }
        let r = Rect::new(
            self.x - dx,
            self.y - dy,
            self.width + 2.0 * dx,
            self.height + 2.0 * dy,
        );
        if r.width >= 0.0 && r.height >= 0.0 {
            r
        } else {
            Rect::EMPTY
        }
    }

    /// Every coordinate multiplied (WPF `Rect.Scale`): a negative factor mirrors it about
    /// the origin, keeping the sides positive.
    pub fn scale(&self, sx: f64, sy: f64) -> Rect {
        if self.is_empty() {
            return *self;
        }
        let mut r = Rect::new(self.x * sx, self.y * sy, self.width * sx, self.height * sy);
        if sx < 0.0 {
            r.x += r.width;
            r.width = -r.width;
        }
        if sy < 0.0 {
            r.y += r.height;
            r.height = -r.height;
        }
        r
    }

    /// The bounds of the four corners after `m`.
    pub fn transform(&self, m: &Matrix) -> Rect {
        if self.is_empty() {
            return *self;
        }
        let corners = [
            self.top_left(),
            self.top_right(),
            self.bottom_left(),
            self.bottom_right(),
        ];
        let mut out = Rect::EMPTY;
        for c in corners {
            out = out.union_point(m.transform(c));
        }
        out
    }
}

/// An integer rectangle in physical screen pixels (monitor and window bounds, capture
/// areas). Sides are never negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub const fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The overlap, or `None` when they share no pixel.
    pub fn intersect(&self, r: &PixelRect) -> Option<PixelRect> {
        let left = self.x.max(r.x);
        let top = self.y.max(r.y);
        let right = self.right().min(r.right());
        let bottom = self.bottom().min(r.bottom());
        (right > left && bottom > top).then(|| PixelRect::from_ltrb(left, top, right, bottom))
    }

    pub fn union(&self, r: &PixelRect) -> PixelRect {
        if self.is_empty() {
            return *r;
        }
        if r.is_empty() {
            return *self;
        }
        PixelRect::from_ltrb(
            self.x.min(r.x),
            self.y.min(r.y),
            self.right().max(r.right()),
            self.bottom().max(r.bottom()),
        )
    }

    pub fn to_rect(&self) -> Rect {
        Rect::new(
            self.x as f64,
            self.y as f64,
            self.width as f64,
            self.height as f64,
        )
    }

    /// The pixels a fractional rectangle covers: floor of the near edges, ceiling of the
    /// far ones.
    pub fn covering(r: &Rect) -> PixelRect {
        if r.is_empty() {
            return PixelRect::default();
        }
        PixelRect::from_ltrb(
            r.left().floor() as i32,
            r.top().floor() as i32,
            r.right().ceil() as i32,
            r.bottom().ceil() as i32,
        )
    }

    /// Rounded to the nearest pixel on every edge.
    pub fn rounded(r: &Rect) -> PixelRect {
        if r.is_empty() {
            return PixelRect::default();
        }
        PixelRect::from_ltrb(
            r.left().round() as i32,
            r.top().round() as i32,
            r.right().round() as i32,
            r.bottom().round() as i32,
        )
    }
}

/// A 2-D affine transform in WPF's layout: row vectors, so a point maps to
/// `(x*m11 + y*m21 + offset_x, x*m12 + y*m22 + offset_y)` and `a * b` applies `a` first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix {
    pub m11: f64,
    pub m12: f64,
    pub m21: f64,
    pub m22: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl Default for Matrix {
    fn default() -> Self {
        Matrix::IDENTITY
    }
}

impl Matrix {
    pub const IDENTITY: Matrix = Matrix {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        offset_x: 0.0,
        offset_y: 0.0,
    };

    pub const fn new(m11: f64, m12: f64, m21: f64, m22: f64, offset_x: f64, offset_y: f64) -> Self {
        Self {
            m11,
            m12,
            m21,
            m22,
            offset_x,
            offset_y,
        }
    }

    pub const fn translation(dx: f64, dy: f64) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, dx, dy)
    }

    pub const fn scaling(sx: f64, sy: f64) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// Scaling about `(cx, cy)`.
    pub fn scaling_at(sx: f64, sy: f64, cx: f64, cy: f64) -> Self {
        Self::new(sx, 0.0, 0.0, sy, cx - sx * cx, cy - sy * cy)
    }

    /// Clockwise rotation on a y-down screen by `degrees` about the origin.
    pub fn rotation(degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self::new(c, s, -s, c, 0.0, 0.0)
    }

    pub fn is_identity(&self) -> bool {
        *self == Matrix::IDENTITY
    }

    pub fn determinant(&self) -> f64 {
        self.m11 * self.m22 - self.m12 * self.m21
    }

    pub fn has_inverse(&self) -> bool {
        self.determinant().abs() > f64::EPSILON
    }

    /// The inverse, or `None` for a singular matrix.
    pub fn inverted(&self) -> Option<Matrix> {
        let det = self.determinant();
        if det.abs() <= f64::EPSILON {
            return None;
        }
        let inv = 1.0 / det;
        Some(Matrix::new(
            self.m22 * inv,
            -self.m12 * inv,
            -self.m21 * inv,
            self.m11 * inv,
            (self.m21 * self.offset_y - self.offset_x * self.m22) * inv,
            (self.offset_x * self.m12 - self.m11 * self.offset_y) * inv,
        ))
    }

    /// `self`, then `next`.
    pub fn then(&self, next: &Matrix) -> Matrix {
        *self * *next
    }

    pub fn transform(&self, p: Point) -> Point {
        Point::new(
            p.x * self.m11 + p.y * self.m21 + self.offset_x,
            p.x * self.m12 + p.y * self.m22 + self.offset_y,
        )
    }

    /// A vector ignores the translation.
    pub fn transform_vector(&self, v: Vector) -> Vector {
        Vector::new(
            v.x * self.m11 + v.y * self.m21,
            v.x * self.m12 + v.y * self.m22,
        )
    }
}

impl Mul for Matrix {
    type Output = Matrix;
    fn mul(self, b: Matrix) -> Matrix {
        let a = self;
        Matrix::new(
            a.m11 * b.m11 + a.m12 * b.m21,
            a.m11 * b.m12 + a.m12 * b.m22,
            a.m21 * b.m11 + a.m22 * b.m21,
            a.m21 * b.m12 + a.m22 * b.m22,
            a.offset_x * b.m11 + a.offset_y * b.m21 + b.offset_x,
            a.offset_x * b.m12 + a.offset_y * b.m22 + b.offset_y,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_rect_behaves_like_wpf() {
        assert!(Rect::EMPTY.is_empty());
        assert!(!Rect::EMPTY.contains(Point::ORIGIN));
        let r = Rect::new(1.0, 2.0, 3.0, 4.0);
        assert_eq!(Rect::EMPTY.union(&r), r);
        assert_eq!(r.union(&Rect::EMPTY), r);
        assert_eq!(r.offset(5.0, 5.0).x, 6.0);
        assert!(Rect::EMPTY.offset(1.0, 1.0).is_empty());
    }

    #[test]
    fn contains_is_inclusive_of_edges() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(r.contains(Point::new(10.0, 10.0)));
        assert!(r.contains(Point::new(0.0, 0.0)));
        assert!(!r.contains(Point::new(10.01, 5.0)));
    }

    #[test]
    fn touching_rects_intersect_in_a_zero_width_rect() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(10.0, 0.0, 5.0, 5.0);
        assert!(a.intersects_with(&b));
        assert_eq!(a.intersect(&b), Rect::new(10.0, 0.0, 0.0, 5.0));
        assert!(a.intersect(&Rect::new(11.0, 0.0, 1.0, 1.0)).is_empty());
    }

    #[test]
    fn from_points_orders_the_corners() {
        let r = Rect::from_points(Point::new(5.0, 1.0), Point::new(2.0, 7.0));
        assert_eq!(r, Rect::new(2.0, 1.0, 3.0, 6.0));
    }

    #[test]
    fn inflate_past_zero_is_empty() {
        let r = Rect::new(0.0, 0.0, 4.0, 4.0);
        assert_eq!(r.inflate(1.0, 1.0), Rect::new(-1.0, -1.0, 6.0, 6.0));
        assert!(r.inflate(-3.0, 0.0).is_empty());
    }

    #[test]
    fn matrix_product_applies_left_first() {
        let m = Matrix::translation(10.0, 0.0) * Matrix::scaling(2.0, 2.0);
        assert_eq!(m.transform(Point::new(1.0, 1.0)), Point::new(22.0, 2.0));
        let inv = m.inverted().unwrap();
        let p = inv.transform(Point::new(22.0, 2.0));
        assert!((p.x - 1.0).abs() < 1e-12 && (p.y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn rotation_turns_clockwise_on_screen() {
        let p = Matrix::rotation(90.0).transform(Point::new(1.0, 0.0));
        assert!(p.x.abs() < 1e-12 && (p.y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn pixel_rect_intersect_and_cover() {
        let a = PixelRect::new(0, 0, 10, 10);
        assert_eq!(
            a.intersect(&PixelRect::new(5, 5, 10, 10)),
            Some(PixelRect::new(5, 5, 5, 5))
        );
        assert_eq!(a.intersect(&PixelRect::new(10, 0, 1, 1)), None);
        assert_eq!(
            PixelRect::covering(&Rect::new(0.5, 0.5, 1.0, 1.0)),
            PixelRect::new(0, 0, 2, 2)
        );
    }
}
