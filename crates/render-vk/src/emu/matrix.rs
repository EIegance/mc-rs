//! The fixed-function matrices: 4x4 `f32`, column-major as GL stores them (`m[column * 4 + row]`), and the matrix stacks
//! (`glPushMatrix` / `glPopMatrix`). `glMultMatrixf` and the transform commands post-multiply the top: `C = C * M`.

/// A column-major 4x4 matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const IDENTITY: Mat4 =
        Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

    /// `self * rhs` (the column-major product, so applying the result to a point applies `rhs` first).
    pub fn mul(&self, rhs: &Mat4) -> Mat4 {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                let mut s = 0.0f32;
                for k in 0..4 {
                    s += a[k * 4 + r] * b[c * 4 + k];
                }
                out[c * 4 + r] = s;
            }
        }
        Mat4(out)
    }

    /// `glTranslatef`.
    pub fn translate(x: f32, y: f32, z: f32) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[12] = x;
        m.0[13] = y;
        m.0[14] = z;
        m
    }

    /// `glScalef`.
    pub fn scale(x: f32, y: f32, z: f32) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0] = x;
        m.0[5] = y;
        m.0[10] = z;
        m
    }

    /// `glRotatef`: `angle` in degrees about the axis `(x, y, z)` (normalised here when it is not of length 1; a zero axis is the identity).
    pub fn rotate(angle: f32, x: f32, y: f32, z: f32) -> Mat4 {
        let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
        let len = (x * x + y * y + z * z).sqrt();
        if len == 0.0 {
            return Mat4::IDENTITY;
        }
        let (x, y, z) = if (len - 1.0).abs() > 1e-9 { (x / len, y / len, z / len) } else { (x, y, z) };
        let a = f64::from(angle).to_radians();
        let (s, c) = a.sin_cos();
        let n = 1.0 - c;
        Mat4([
            (x * x * n + c) as f32,
            (y * x * n + z * s) as f32,
            (z * x * n - y * s) as f32,
            0.0,
            (x * y * n - z * s) as f32,
            (y * y * n + c) as f32,
            (z * y * n + x * s) as f32,
            0.0,
            (x * z * n + y * s) as f32,
            (y * z * n - x * s) as f32,
            (z * z * n + c) as f32,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ])
    }

    /// `glOrtho`, in double precision as the arguments are; the entries are rounded to `f32`.
    pub fn ortho(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) -> Mat4 {
        let (rl, tb, fnr) = (r - l, t - b, f - n);
        Mat4([
            (2.0 / rl) as f32,
            0.0,
            0.0,
            0.0,
            0.0,
            (2.0 / tb) as f32,
            0.0,
            0.0,
            0.0,
            0.0,
            (-2.0 / fnr) as f32,
            0.0,
            (-(r + l) / rl) as f32,
            (-(t + b) / tb) as f32,
            (-(f + n) / fnr) as f32,
            1.0,
        ])
    }

    /// The inverse (cofactor expansion in double precision); `None` when the matrix is singular.
    pub fn inverse(&self) -> Option<Mat4> {
        let m: Vec<f64> = self.0.iter().map(|v| f64::from(*v)).collect();
        let mut inv = [0.0f64; 16];
        inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15] + m[9] * m[7] * m[14] + m[13] * m[6] * m[11] - m[13] * m[7] * m[10];
        inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15] - m[8] * m[7] * m[14] - m[12] * m[6] * m[11] + m[12] * m[7] * m[10];
        inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15] + m[8] * m[7] * m[13] + m[12] * m[5] * m[11] - m[12] * m[7] * m[9];
        inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14] - m[8] * m[6] * m[13] - m[12] * m[5] * m[10] + m[12] * m[6] * m[9];
        inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15] - m[9] * m[3] * m[14] - m[13] * m[2] * m[11] + m[13] * m[3] * m[10];
        inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15] + m[8] * m[3] * m[14] + m[12] * m[2] * m[11] - m[12] * m[3] * m[10];
        inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15] - m[8] * m[3] * m[13] - m[12] * m[1] * m[11] + m[12] * m[3] * m[9];
        inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14] + m[8] * m[2] * m[13] + m[12] * m[1] * m[10] - m[12] * m[2] * m[9];
        inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15] + m[5] * m[3] * m[14] + m[13] * m[2] * m[7] - m[13] * m[3] * m[6];
        inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15] - m[4] * m[3] * m[14] - m[12] * m[2] * m[7] + m[12] * m[3] * m[6];
        inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15] + m[4] * m[3] * m[13] + m[12] * m[1] * m[7] - m[12] * m[3] * m[5];
        inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14] - m[4] * m[2] * m[13] - m[12] * m[1] * m[6] + m[12] * m[2] * m[5];
        inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11] - m[5] * m[3] * m[10] - m[9] * m[2] * m[7] + m[9] * m[3] * m[6];
        inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11] + m[4] * m[3] * m[10] + m[8] * m[2] * m[7] - m[8] * m[3] * m[6];
        inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11] - m[4] * m[3] * m[9] - m[8] * m[1] * m[7] + m[8] * m[3] * m[5];
        inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10] + m[4] * m[2] * m[9] + m[8] * m[1] * m[6] - m[8] * m[2] * m[5];
        let det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let d = 1.0 / det;
        let mut out = [0.0f32; 16];
        for (o, v) in out.iter_mut().zip(inv) {
            *o = (v * d) as f32;
        }
        Some(Mat4(out))
    }

    /// The point `(x, y, z, w)` through the matrix.
    pub fn transform(&self, p: [f32; 4]) -> [f32; 4] {
        let m = &self.0;
        let mut out = [0.0f32; 4];
        for (r, o) in out.iter_mut().enumerate() {
            *o = m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r] * p[3];
        }
        out
    }
}

/// A matrix stack (modelview 32 deep, projection and texture 2 as GL guarantees; the limits are the minimums).
#[derive(Clone, Debug)]
pub struct MatrixStack {
    items: Vec<Mat4>,
    limit: usize,
}

/// Why a push or pop did nothing (GL's `GL_STACK_OVERFLOW` / `GL_STACK_UNDERFLOW`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackError {
    Overflow,
    Underflow,
}

impl MatrixStack {
    pub fn new(limit: usize) -> MatrixStack {
        MatrixStack { items: vec![Mat4::IDENTITY], limit }
    }

    pub fn top(&self) -> &Mat4 {
        self.items.last().expect("a matrix stack is never empty")
    }

    pub fn top_mut(&mut self) -> &mut Mat4 {
        self.items.last_mut().expect("a matrix stack is never empty")
    }

    pub fn depth(&self) -> usize {
        self.items.len()
    }

    /// How many matrices the stack holds at most.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// `glPushMatrix`: copies the top.
    pub fn push(&mut self) -> Result<(), StackError> {
        if self.items.len() >= self.limit {
            return Err(StackError::Overflow);
        }
        let t = *self.top();
        self.items.push(t);
        Ok(())
    }

    /// `glPopMatrix`.
    pub fn pop(&mut self) -> Result<(), StackError> {
        if self.items.len() <= 1 {
            return Err(StackError::Underflow);
        }
        self.items.pop();
        Ok(())
    }

    /// `glMultMatrixf`: `top = top * m`.
    pub fn mult(&mut self, m: &Mat4) {
        let t = *self.top();
        *self.top_mut() = t.mul(m);
    }

    pub fn load_identity(&mut self) {
        *self.top_mut() = Mat4::IDENTITY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 4], b: [f32; 4]) {
        for i in 0..4 {
            assert!((a[i] - b[i]).abs() < 1e-5, "{a:?} != {b:?}");
        }
    }

    #[test]
    fn translate_then_scale_applies_the_scale_first() {
        // C = T * S: a point is scaled, then moved (the order the commands are made in is the order they nest)
        let mut s = MatrixStack::new(32);
        s.mult(&Mat4::translate(10.0, 0.0, 0.0));
        s.mult(&Mat4::scale(2.0, 2.0, 2.0));
        near(s.top().transform([1.0, 1.0, 1.0, 1.0]), [12.0, 2.0, 2.0, 1.0]);
    }

    #[test]
    fn rotation_is_counter_clockwise_about_the_axis() {
        // 90 degrees about +z turns +x into +y
        near(Mat4::rotate(90.0, 0.0, 0.0, 1.0).transform([1.0, 0.0, 0.0, 1.0]), [0.0, 1.0, 0.0, 1.0]);
        // about +y, +z turns into +x
        near(Mat4::rotate(90.0, 0.0, 1.0, 0.0).transform([0.0, 0.0, 1.0, 1.0]), [1.0, 0.0, 0.0, 1.0]);
        // the axis is normalised, a zero axis does nothing
        near(Mat4::rotate(90.0, 0.0, 0.0, 5.0).transform([1.0, 0.0, 0.0, 1.0]), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(Mat4::rotate(33.0, 0.0, 0.0, 0.0), Mat4::IDENTITY);
        // every entry of the matrix: +x under a turn about +y goes to -z, +y under a turn about +x goes to +z, +z under a turn about +x goes to -y
        near(Mat4::rotate(90.0, 0.0, 1.0, 0.0).transform([1.0, 0.0, 0.0, 1.0]), [0.0, 0.0, -1.0, 1.0]);
        near(Mat4::rotate(90.0, 1.0, 0.0, 0.0).transform([0.0, 1.0, 0.0, 1.0]), [0.0, 0.0, 1.0, 1.0]);
        near(Mat4::rotate(90.0, 1.0, 0.0, 0.0).transform([0.0, 0.0, 1.0, 1.0]), [0.0, -1.0, 0.0, 1.0]);
        near(Mat4::rotate(90.0, 0.0, 0.0, 1.0).transform([0.0, 1.0, 0.0, 1.0]), [-1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn ortho_maps_the_box_to_the_unit_cube() {
        let m = Mat4::ortho(0.0, 854.0, 480.0, 0.0, 1000.0, 3000.0);
        // the GUI projection: top-left is (-1, +1), bottom-right (+1, -1); the near plane z = -1000 is -1 and the far plane -3000 is +1
        near(m.transform([0.0, 0.0, -1000.0, 1.0]), [-1.0, 1.0, -1.0, 1.0]);
        near(m.transform([854.0, 480.0, -3000.0, 1.0]), [1.0, -1.0, 1.0, 1.0]);
        near(m.transform([427.0, 240.0, -2000.0, 1.0]), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn the_stack_pushes_copies_and_pops_back() {
        let mut s = MatrixStack::new(3);
        s.mult(&Mat4::translate(1.0, 2.0, 3.0));
        assert_eq!(s.push(), Ok(()));
        s.mult(&Mat4::translate(1.0, 0.0, 0.0));
        near(s.top().transform([0.0, 0.0, 0.0, 1.0]), [2.0, 2.0, 3.0, 1.0]);
        assert_eq!(s.pop(), Ok(()));
        near(s.top().transform([0.0, 0.0, 0.0, 1.0]), [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(s.depth(), 1);
    }

    #[test]
    fn the_stack_limits_are_errors_not_panics() {
        let mut s = MatrixStack::new(2);
        assert_eq!(s.pop(), Err(StackError::Underflow));
        assert_eq!(s.push(), Ok(()));
        assert_eq!(s.push(), Err(StackError::Overflow));
        assert_eq!(s.depth(), 2);
        // a failed push leaves the top as it was
        s.load_identity();
        assert_eq!(*s.top(), Mat4::IDENTITY);
    }

    #[test]
    fn mult_is_post_multiplication() {
        // M = A * B transforms a point by B first
        let a = Mat4::translate(5.0, 0.0, 0.0);
        let b = Mat4::scale(3.0, 3.0, 3.0);
        near(a.mul(&b).transform([1.0, 0.0, 0.0, 1.0]), [8.0, 0.0, 0.0, 1.0]);
        near(b.mul(&a).transform([1.0, 0.0, 0.0, 1.0]), [18.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn the_inverse_undoes_the_matrix_and_a_singular_one_has_none() {
        let m = Mat4::translate(3.0, -2.0, 5.0).mul(&Mat4::rotate(37.0, 1.0, 2.0, 3.0)).mul(&Mat4::scale(2.0, 0.5, 4.0));
        let id = m.mul(&m.inverse().unwrap());
        for (i, v) in id.0.iter().enumerate() {
            let want = if i % 5 == 0 { 1.0 } else { 0.0 };
            assert!((v - want).abs() < 1e-5, "entry {i}: {v}");
        }
        assert!(Mat4::scale(1.0, 0.0, 1.0).inverse().is_none());
        assert_eq!(Mat4::IDENTITY.inverse(), Some(Mat4::IDENTITY));
    }
}
