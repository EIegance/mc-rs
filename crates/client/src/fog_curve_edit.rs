//! The operations of the in-game fog curve editor (slice VK-UI; **not vanilla**, an extension): add, move and remove points of a
//! [`FogCurve`] and map them to the pixels of the graph. No drawing here (`fog_curve_screen.rs` draws and calls these).
//!
//! The editor keeps the points in thousandths (`i32`), so every edit lands on a value the options file prints cleanly (`0.25`, not
//! `0.2500001`) and the neighbours of a point keep a gap of [`MIN_GAP`] thousandths: x stays strictly increasing, the one thing
//! [`FogCurve::new`] insists on. The two end points sit at x = 0 and x = 1 (`CurveEdit::new` extends a curve that starts later / ends
//! earlier with a flat point at the end, which is the same function: before the first point and after the last the amount is flat).
//! They can be moved up and down, never sideways, and never removed.

use crate::fog_options::{FogCurve, MAX_CURVE_POINTS};

/// The units of a coordinate: thousandths.
pub const SCALE: i32 = 1000;
/// The least distance between the x of two points, in thousandths (one per cent of the render distance).
pub const MIN_GAP: i32 = 10;

/// Why [`CurveEdit::add`] did not add a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddError {
    /// [`MAX_CURVE_POINTS`] points already.
    Full,
    /// Closer than [`MIN_GAP`] to the point with this index.
    TooClose(usize),
}

/// A fog curve being edited: points in thousandths, x strictly increasing with a gap of [`MIN_GAP`], the first at x = 0 and the last at 1000.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurveEdit {
    points: Vec<(i32, i32)>,
}

fn to_thousandths(v: f32) -> i32 {
    ((v * SCALE as f32).round() as i32).clamp(0, SCALE)
}

impl CurveEdit {
    /// The editor's points for `curve`: thousandths, and a flat point added at x = 0 / x = 1 when the curve starts later / ends earlier (with
    /// the most points already, the end point is moved to x = 0 / 1 instead).
    pub fn new(curve: &FogCurve) -> CurveEdit {
        let mut points: Vec<(i32, i32)> = curve.points().iter().map(|&(x, y)| (to_thousandths(x), to_thousandths(y))).collect();
        // (two points of the curve may round to the same thousandth: the later one moves up by the gap, or goes if it passes 1000)
        let mut fixed: Vec<(i32, i32)> = Vec::with_capacity(points.len());
        for p in points.drain(..) {
            match fixed.last() {
                Some(&(px, _)) if p.0 < px + MIN_GAP => {
                    if px + MIN_GAP <= SCALE {
                        fixed.push((px + MIN_GAP, p.1));
                    }
                }
                _ => fixed.push(p),
            }
        }
        let mut points = fixed;
        if points[0].0 > 0 {
            if points.len() < MAX_CURVE_POINTS && points[0].0 >= MIN_GAP {
                points.insert(0, (0, points[0].1));
            } else {
                points[0].0 = 0;
            }
        }
        let last = points.len() - 1;
        if points[last].0 < SCALE {
            if points.len() < MAX_CURVE_POINTS && points[last].0 <= SCALE - MIN_GAP {
                points.push((SCALE, points[last].1));
            } else {
                points[last].0 = SCALE;
            }
        }
        CurveEdit { points }
    }

    /// Vanilla's linear fog: none up to a quarter of the render distance, full at it.
    pub fn vanilla() -> CurveEdit {
        CurveEdit::new(&FogCurve::default())
    }

    /// The points in thousandths.
    pub fn points(&self) -> &[(i32, i32)] {
        &self.points
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// The points as the curve's floats.
    pub fn floats(&self) -> Vec<(f32, f32)> {
        self.points.iter().map(|&(x, y)| (x as f32 / SCALE as f32, y as f32 / SCALE as f32)).collect()
    }

    /// The curve being edited. The editor keeps its rules (2 to 16 points, x strictly increasing), so this does not fail.
    pub fn curve(&self) -> FogCurve {
        FogCurve::new(self.floats()).expect("the editor's points are a valid curve")
    }

    /// The fog amount (0 to 1) at `x` (a share of the render distance) on the line through the points.
    pub fn amount(&self, x: f32) -> f32 {
        self.curve().amount(x)
    }

    /// The index of the point nearest to the pixel (`mx`, `my`) if it lies within `radius` pixels of it; `pixel_of` maps a point (x, y in 0 to 1) to a pixel.
    pub fn nearest(&self, mx: f32, my: f32, radius: f32, pixel_of: &dyn Fn(f32, f32) -> (f32, f32)) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (i, &(x, y)) in self.points.iter().enumerate() {
            let (px, py) = pixel_of(x as f32 / SCALE as f32, y as f32 / SCALE as f32);
            let d = (px - mx) * (px - mx) + (py - my) * (py - my);
            if d <= radius * radius && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Adds a point at (`x`, `y`) (limited to 0 to 1, rounded to thousandths) and returns its index.
    pub fn add(&mut self, x: f32, y: f32) -> Result<usize, AddError> {
        if self.points.len() >= MAX_CURVE_POINTS {
            return Err(AddError::Full);
        }
        let (x, y) = (to_thousandths(x), to_thousandths(y));
        let at = self.points.iter().position(|p| p.0 > x).unwrap_or(self.points.len());
        // (`at` is at least 1 and at most len - 1 once the ends are there: x = 0 and x = 1000 are too close to an end to be added)
        if at > 0 && x - self.points[at - 1].0 < MIN_GAP {
            return Err(AddError::TooClose(at - 1));
        }
        if at < self.points.len() && self.points[at].0 - x < MIN_GAP {
            return Err(AddError::TooClose(at));
        }
        self.points.insert(at, (x, y));
        Ok(at)
    }

    /// Moves point `i` towards (`x`, `y`): y is limited to 0 to 1; x of an interior point stays [`MIN_GAP`] away from its neighbours, the end
    /// points keep their x. Returns where it ended up, in thousandths.
    pub fn move_to(&mut self, i: usize, x: f32, y: f32) -> (i32, i32) {
        let y = to_thousandths(y);
        let last = self.points.len() - 1;
        let x = if i == 0 || i == last {
            self.points[i].0
        } else {
            let lo = self.points[i - 1].0 + MIN_GAP;
            let hi = self.points[i + 1].0 - MIN_GAP;
            to_thousandths(x).clamp(lo, hi.max(lo))
        };
        self.points[i] = (x, y);
        (x, y)
    }

    /// Removes point `i`. The end points stay (false), and so do the last two points (a curve has at least two).
    pub fn remove(&mut self, i: usize) -> bool {
        if i == 0 || i + 1 >= self.points.len() || self.points.len() <= 2 {
            return false;
        }
        self.points.remove(i);
        true
    }
}

/// The graph's rectangle on the screen, in pixels: x runs from 0 (the player) to 1 (the end of the render distance) left to right, y from 0
/// (no fog) at the bottom to 1 (full fog) at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Graph {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Graph {
    /// The pixel of the point (x, y), both 0 to 1.
    pub fn pixel_of(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x as f32 + x * self.w as f32, self.y as f32 + (1.0 - y) * self.h as f32)
    }

    /// The point (x, y) of a pixel, limited to 0 to 1.
    pub fn point_at(&self, mx: i32, my: i32) -> (f32, f32) {
        let x = (mx - self.x) as f32 / self.w as f32;
        let y = 1.0 - (my - self.y) as f32 / self.h as f32;
        (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }

    /// Whether the pixel is inside the rectangle (the border included).
    pub fn contains(&self, mx: i32, my: i32) -> bool {
        mx >= self.x && my >= self.y && mx <= self.x + self.w && my <= self.y + self.h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(points: &[(i32, i32)]) -> CurveEdit {
        CurveEdit { points: points.to_vec() }
    }

    #[test]
    fn vanilla_fog_gets_flat_points_at_both_ends_and_the_same_shape() {
        let e = CurveEdit::vanilla();
        assert_eq!(e.points(), &[(0, 0), (250, 0), (1000, 1000)]);
        let c = FogCurve::default();
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            assert!((e.amount(x) - c.amount(x)).abs() < 1e-6, "x {x}");
        }
        // a curve that already spans 0 to 1 is not changed
        let full = FogCurve::parse("0:0.5,0.5:0,1:1").unwrap();
        assert_eq!(CurveEdit::new(&full).points(), &[(0, 500), (500, 0), (1000, 1000)]);
        // a curve that ends early is flat after its last point
        let early = FogCurve::parse("0:0,0.5:0.4").unwrap();
        assert_eq!(CurveEdit::new(&early).points(), &[(0, 0), (500, 400), (1000, 400)]);
    }

    #[test]
    fn a_curve_with_the_most_points_moves_its_ends_instead_of_adding_points() {
        let pts: Vec<String> = (0..16).map(|i| format!("{}:{}", 0.02 + i as f32 * 0.05, 0.5)).collect();
        let c = FogCurve::parse(&pts.join(",")).unwrap();
        let e = CurveEdit::new(&c);
        assert_eq!(e.len(), 16);
        assert_eq!((e.points()[0].0, e.points()[15].0), (0, 1000));
    }

    #[test]
    fn new_points_are_sorted_in_rounded_and_limited() {
        let mut e = CurveEdit::vanilla();
        assert_eq!(e.add(0.5, 0.2), Ok(2));
        assert_eq!(e.points(), &[(0, 0), (250, 0), (500, 200), (1000, 1000)]);
        // rounded to thousandths, y limited to 0 to 1
        assert_eq!(e.add(0.12345, 7.0), Ok(1));
        assert_eq!(e.points()[1], (123, 1000));
        assert_eq!(e.add(0.8, -3.0), Ok(4));
        assert_eq!(e.points()[4], (800, 0));
    }

    #[test]
    fn a_point_too_close_to_another_is_refused_with_the_neighbour() {
        let mut e = CurveEdit::vanilla();
        // x = 0 and x = 1 belong to the end points
        assert_eq!(e.add(0.005, 0.5), Err(AddError::TooClose(0)));
        assert_eq!(e.add(0.995, 0.5), Err(AddError::TooClose(2)));
        assert_eq!(e.add(0.255, 0.5), Err(AddError::TooClose(1)));
        assert_eq!(e.add(0.241, 0.5), Err(AddError::TooClose(1)));
        // the gap itself is fine
        assert_eq!(e.add(0.26, 0.5), Ok(2));
        assert_eq!(e.add(0.25 - 0.01, 0.5), Ok(1));
    }

    #[test]
    fn the_curve_holds_at_most_sixteen_points() {
        let mut e = CurveEdit::vanilla();
        let mut added = 0;
        for i in 1..=40 {
            if e.add(i as f32 * 0.024, 0.5).is_ok() {
                added += 1;
            }
        }
        assert_eq!(e.len(), MAX_CURVE_POINTS);
        assert_eq!(added, MAX_CURVE_POINTS - 3);
        assert_eq!(e.add(0.9999, 0.0), Err(AddError::Full));
        assert!(FogCurve::new(e.floats()).is_ok());
    }

    #[test]
    fn a_moved_point_stays_between_its_neighbours() {
        let mut e = edit(&[(0, 0), (300, 100), (600, 500), (1000, 1000)]);
        assert_eq!(e.move_to(1, 0.4, 0.7), (400, 700));
        // not past the next point: one gap before it
        assert_eq!(e.move_to(1, 0.9, 0.7), (590, 700));
        // not past the previous point
        assert_eq!(e.move_to(1, -0.5, 2.0), (10, 1000));
        assert_eq!(e.move_to(2, 0.0, 0.0), (20, 0));
        assert!(FogCurve::new(e.floats()).is_ok());
    }

    #[test]
    fn the_end_points_move_up_and_down_only() {
        let mut e = edit(&[(0, 0), (300, 100), (1000, 1000)]);
        assert_eq!(e.move_to(0, 0.5, 0.4), (0, 400));
        assert_eq!(e.move_to(2, 0.2, 0.1), (1000, 100));
    }

    #[test]
    fn the_end_points_stay_and_so_do_two_points() {
        let mut e = edit(&[(0, 0), (300, 100), (600, 500), (1000, 1000)]);
        assert!(!e.remove(0));
        assert!(!e.remove(3));
        assert!(e.remove(1));
        assert_eq!(e.points(), &[(0, 0), (600, 500), (1000, 1000)]);
        assert!(e.remove(1));
        assert_eq!(e.points(), &[(0, 0), (1000, 1000)]);
        assert!(!e.remove(1));
        assert_eq!(e.len(), 2);
    }

    #[test]
    fn the_point_under_the_pointer_is_the_nearest_within_the_radius() {
        let g = Graph { x: 100, y: 50, w: 200, h: 100 };
        let e = edit(&[(0, 0), (500, 500), (520, 500), (1000, 1000)]);
        let map = |x: f32, y: f32| g.pixel_of(x, y);
        // point 1 is at (200, 100), point 2 at (204, 100)
        assert_eq!(e.nearest(200.0, 100.0, 4.0, &map), Some(1));
        assert_eq!(e.nearest(204.0, 100.0, 4.0, &map), Some(2));
        assert_eq!(e.nearest(202.5, 100.0, 4.0, &map), Some(2));
        assert_eq!(e.nearest(210.0, 100.0, 4.0, &map), None);
        // the ends sit on the corners of the graph
        assert_eq!(e.nearest(100.0, 150.0, 3.0, &map), Some(0));
        assert_eq!(e.nearest(300.0, 50.0, 3.0, &map), Some(3));
    }

    #[test]
    fn the_graph_maps_pixels_and_points_both_ways() {
        let g = Graph { x: 100, y: 50, w: 200, h: 100 };
        assert_eq!(g.pixel_of(0.0, 0.0), (100.0, 150.0));
        assert_eq!(g.pixel_of(1.0, 1.0), (300.0, 50.0));
        assert_eq!(g.pixel_of(0.25, 0.5), (150.0, 100.0));
        assert_eq!(g.point_at(150, 100), (0.25, 0.5));
        // outside the rectangle the point is limited
        assert_eq!(g.point_at(0, 1000), (0.0, 0.0));
        assert_eq!(g.point_at(1000, -5), (1.0, 1.0));
        assert!(g.contains(100, 50) && g.contains(300, 150) && !g.contains(301, 100) && !g.contains(200, 49));
    }

    #[test]
    fn the_edited_curve_is_the_text_the_file_holds() {
        let mut e = CurveEdit::vanilla();
        e.add(0.5, 0.2).unwrap();
        assert_eq!(e.curve().to_string(), "0:0,0.25:0,0.5:0.2,1:1");
        let back = FogCurve::parse(&e.curve().to_string()).unwrap();
        assert_eq!(CurveEdit::new(&back), e);
    }

    #[test]
    fn thousandths_that_round_together_are_pulled_apart() {
        let c = FogCurve::parse("0:0,0.5001:0.2,0.5002:0.4,1:1").unwrap();
        let e = CurveEdit::new(&c);
        let xs: Vec<i32> = e.points().iter().map(|p| p.0).collect();
        assert!(xs.windows(2).all(|w| w[1] - w[0] >= MIN_GAP), "{xs:?}");
        assert!(FogCurve::new(e.floats()).is_ok());
    }
}
