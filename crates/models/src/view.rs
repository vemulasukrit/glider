//! What the model is looking at, and where it last pointed.
//!
//! Models give positions in the last full picture they were sent. They are checked here,
//! before anything on screen moves: a click outside the picture is a mistake, and the
//! model should hear about it instead of hitting whatever is at the edge.

use glider_core::{Picture, Point};
use serde_json::Value;

/// Models are sometimes off by a pixel or two at the very edge. That is not worth a turn.
const SLACK: f64 = 3.0;

#[derive(Clone, Debug, Default)]
pub struct View {
    /// The last full picture.
    picture: Option<Picture>,
    /// How far positions may go, width and height. Zero before the first picture.
    room: (u32, u32),
    /// Where the model last pointed. Some of its clicks mean "where the pointer is now",
    /// and this is where the model believes it to be.
    pointer: Option<Point>,
}

impl View {
    /// A new full picture was sent. The pointer keeps its place on the desktop.
    pub fn show(&mut self, new: &Picture) {
        if let (Some(old), Some(at)) = (&self.picture, self.pointer) {
            let (x, y) = new.from_desktop(old.to_desktop(at.x.into(), at.y.into()));
            let visible = x >= 0 && y >= 0 && x < new.w as i32 && y < new.h as i32;
            self.pointer = visible.then_some(Point::new(x, y));
        }
        self.room = (new.w, new.h);
        self.picture = Some(new.clone());
    }

    /// A picture was sent that may be full or only a part, for example one the user added.
    /// Positions in either are let through; refusing a good click would be worse.
    pub fn glance(&mut self, other: &Picture) {
        if self.picture.is_none() {
            return self.show(other);
        }
        self.room = (self.room.0.max(other.w), self.room.1.max(other.h));
    }

    /// Where the model last pointed, in the last full picture.
    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// Checks a position the model wrote and remembers it as the place of the pointer.
    pub fn point(&mut self, x: f64, y: f64) -> Result<Point, String> {
        let at = self.check(x, y)?;
        self.pointer = Some(at);
        Ok(at)
    }

    /// The same for a position that is still JSON: `[x, y]` or `{"x": .., "y": ..}`.
    pub fn point_at(&mut self, spot: &Value) -> Result<Point, String> {
        let (x, y) = position(spot).ok_or_else(|| format!("{spot} is not a position. Write [x, y]."))?;
        self.point(x, y)
    }

    /// Checks a rectangle and puts its corners in order.
    pub fn part(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Result<[i32; 4], String> {
        let (a, b) = (self.check(x0.min(x1), y0.min(y1))?, self.check(x0.max(x1), y0.max(y1))?);
        if b.x - a.x < 2 || b.y - a.y < 2 {
            return Err("That part of the picture is too small to look at.".into());
        }
        Ok([a.x, a.y, b.x, b.y])
    }

    fn check(&self, x: f64, y: f64) -> Result<Point, String> {
        let (w, h) = self.room;
        if w == 0 {
            // Without a picture the positions come from a text list, so only nonsense is refused.
            let fine = (0.0..1e5).contains(&x) && (0.0..1e5).contains(&y);
            return if fine { Ok(whole(x, y)) } else { Err(format!("({x}, {y}) is not on the screen.")) };
        }
        let (right, bottom) = (f64::from(w) - 1.0, f64::from(h) - 1.0);
        let inside = (-SLACK..=right + SLACK).contains(&x) && (-SLACK..=bottom + SLACK).contains(&y);
        if !inside {
            return Err(format!("({x}, {y}) is outside the picture, which is {w} wide and {h} high."));
        }
        Ok(whole(x.clamp(0.0, right), y.clamp(0.0, bottom)))
    }
}

fn whole(x: f64, y: f64) -> Point {
    Point::new(x.floor() as i32, y.floor() as i32)
}

/// Reads `[x, y]`, `{"x": .., "y": ..}`, or either of them written as text.
pub fn position(spot: &Value) -> Option<(f64, f64)> {
    match spot {
        Value::Array(pair) if pair.len() == 2 => Some((number(&pair[0])?, number(&pair[1])?)),
        Value::Object(fields) => Some((number(fields.get("x")?)?, number(fields.get("y")?)?)),
        Value::String(text) => match serde_json::from_str(text).ok()? {
            Value::String(_) => None,
            inner => position(&inner),
        },
        _ => None,
    }
}

/// Reads a number, also when it was written as text.
pub fn number(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// Whole wheel clicks from whatever number the model wrote. Nothing sensible is longer than
/// this, and a slip of the pen must not scroll on for minutes.
pub fn wheel(clicks: f64) -> i32 {
    clicks.round().clamp(-100.0, 100.0) as i32
}

#[cfg(test)]
pub(crate) fn test_picture(w: u32, h: u32, covers: glider_core::Area) -> Picture {
    Picture { w, h, covers, bytes: std::sync::Arc::from(*b"pixels"), mime: "image/jpeg", print: u64::from(w) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glider_core::Area;
    use serde_json::json;

    #[test]
    fn spots_outside_the_picture_are_refused() {
        let mut v = View::default();
        v.show(&test_picture(1176, 784, Area::new(0, 0, 2256, 1504)));
        assert_eq!(v.point(1175.9, 0.0), Ok(Point::new(1175, 0)));
        assert_eq!(v.point(1177.0, -2.0), Ok(Point::new(1175, 0)));
        let problem = v.point(1200.0, 10.0).unwrap_err();
        assert!(problem.contains("1176 wide and 784 high"), "{problem}");
        assert_eq!(v.pointer(), Some(Point::new(1175, 0)), "a refused spot does not move the pointer");
    }

    #[test]
    fn the_pointer_keeps_its_place_on_the_desktop() {
        let mut v = View::default();
        // A second screen left of the main one, with negative positions.
        v.show(&test_picture(1000, 500, Area::new(-2000, 0, 2000, 1000)));
        v.point(900.0, 100.0).unwrap();
        // The next picture shows only the right half of that screen, at full size.
        v.show(&test_picture(1000, 1000, Area::new(-1000, 0, 1000, 1000)));
        let now = v.pointer().unwrap();
        assert!((now.x - 801).abs() <= 1 && (now.y - 201).abs() <= 1, "{now:?}");
        // The main screen does not show it at all.
        v.show(&test_picture(1000, 1000, Area::new(0, 0, 1920, 1080)));
        assert_eq!(v.pointer(), None);
    }

    #[test]
    fn a_smaller_extra_picture_does_not_forbid_good_spots() {
        let mut v = View::default();
        v.show(&test_picture(1176, 784, Area::new(0, 0, 1920, 1280)));
        v.glance(&test_picture(300, 200, Area::new(0, 0, 300, 200)));
        assert!(v.point(1000.0, 700.0).is_ok());
        v.glance(&test_picture(400, 900, Area::new(0, 0, 400, 900)));
        assert!(v.point(10.0, 890.0).is_ok());
    }

    #[test]
    fn parts_are_put_in_order() {
        let mut v = View::default();
        v.show(&test_picture(100, 100, Area::new(0, 0, 100, 100)));
        assert_eq!(v.part(80.0, 60.0, 20.0, 10.0), Ok([20, 10, 80, 60]));
        assert!(v.part(20.0, 10.0, 20.0, 60.0).is_err());
        assert!(v.part(20.0, 10.0, 500.0, 60.0).is_err());
    }

    #[test]
    fn positions_are_read_in_every_usual_form() {
        for form in [json!([3, 4]), json!({ "x": 3, "y": 4.0 }), json!("[3, 4]"), json!(["3", "4"])] {
            assert_eq!(position(&form), Some((3.0, 4.0)), "{form}");
        }
        for form in [json!([3]), json!("here"), json!(null), json!({ "x": 3 }), json!("\"[3,4]\"")] {
            assert_eq!(position(&form), None, "{form}");
        }
    }
}
